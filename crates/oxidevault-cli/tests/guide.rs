//! Subprocess checks of the guidance the terminal binary gives: help, `status`, `setup`,
//! environments, the waiting line and the next step for each state. A scripted broker
//! stands in for the desktop over the OS-verified transport. Every value is synthetic.

#![cfg(target_os = "macos")]

#[path = "../../oxidevault-access/tests/support/scripted_broker.rs"]
mod scripted_broker;

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use oxidevault_access::credential;
use oxidevault_access::protocol::{
    Bearer, BindingState, Code, Operation, Reply, ResultBody, read_request, write_reply,
};
use oxidevault_access::transport::LocalListener;

use scripted_broker::{Environment, Script, serve};

const WAITING: &str = "Waiting for approval in OxideVault (60 s)…";
/// Stands for a vault field value and for a literal pasted into a template.
const MARKER: &str = "SYNTHETIC_FIELD_MARKER";
const LITERAL: &str = "SYNTHETIC_LITERAL_MARKER";

struct Done {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Done {
    fn assert_no_value(&self) {
        for text in [&self.stdout, &self.stderr] {
            assert!(!text.contains(MARKER) && !text.contains(LITERAL));
        }
    }
}

struct Setup {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    project: PathBuf,
    listener: Option<LocalListener>,
}

impl Setup {
    /// A paired profile, a listening endpoint and a project whose default template
    /// declares one literal and the alias `synthetic`.
    fn new() -> io::Result<Self> {
        let tmp = tempfile::tempdir_in("/private/tmp")?;
        let root = tmp.path().join("profile");
        let project = tmp.path().join("project");
        credential::save(&root, &Bearer::new(bearer())?)?;
        fs::create_dir(&project)?;
        fs::write(
            project.join(".env.oxidevault"),
            format!("PORT={LITERAL}\nTEST_VALUE={{{{synthetic}}}}\n"),
        )?;
        let listener = LocalListener::bind(&root.join("ipc"))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            _tmp: tmp,
            root,
            project,
            listener: Some(listener),
        })
    }

    fn cli(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_oxidevault-cli"));
        cmd.current_dir(&self.project)
            .env("OXIDEVAULT_ACCESS_DIR", &self.root)
            .env("OV_CLI_POLL_MS", "1")
            .args(args);
        cmd
    }

    /// One environment of this project, as the scripted broker knows it.
    fn script(
        &self,
        environment: Option<&str>,
        bindings: &[(&str, BindingState)],
        release: Result<(), Code>,
    ) -> Script {
        let known = Environment {
            bindings: bindings
                .iter()
                .map(|(alias, state)| ((*alias).to_owned(), *state))
                .collect(),
            // A release carries every key of the template: the default one also declares PORT.
            release: release.map(|()| {
                let mut values = BTreeMap::from([("TEST_VALUE".to_owned(), MARKER.to_owned())]);
                if environment.is_none() {
                    values.insert("PORT".to_owned(), "8080".to_owned());
                }
                values
            }),
        };
        Script {
            bearer: bearer(),
            project: self.project.to_str().expect("UTF-8 temporary path").to_owned(),
            environments: BTreeMap::from([(environment.map(str::to_owned), known)]),
            show: Ok(()),
        }
    }

    /// Run the client to completion. `connection` answers each connection it opens, in order.
    fn drive(
        &self,
        cmd: &mut Command,
        input: &[u8],
        mut connection: impl FnMut(&mut UnixStream) -> io::Result<()>,
    ) -> io::Result<Done> {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // Held open until the client exits: a terminal echoes an end of input.
        let mut stdin = child.stdin.take().expect("piped input");
        stdin.write_all(input)?;
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            match self.listener.as_ref().map(LocalListener::accept) {
                Some(Ok(mut stream)) => {
                    // Darwin refuses socket options once the client has already closed its end.
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                    connection(&mut stream)?;
                }
                Some(Err(err)) if err.kind() != ErrorKind::WouldBlock => return Err(err),
                _ => {
                    if child.try_wait()?.is_some() {
                        break;
                    }
                    if Instant::now() >= end {
                        child.kill()?;
                        child.wait()?;
                        return Err(io::Error::other("the client did not finish"));
                    }
                    sleep(Duration::from_millis(5));
                }
            }
        }
        drop(stdin);
        let out = child.wait_with_output()?;
        Ok(Done {
            code: out.status.code(),
            stdout: String::from_utf8(out.stdout).expect("UTF-8 output"),
            stderr: String::from_utf8(out.stderr).expect("UTF-8 diagnostics"),
        })
    }

    /// Run the client against one script. Returns the operations the broker saw.
    fn scripted(&self, args: &[&str], script: &Script) -> io::Result<(Done, Vec<String>)> {
        let mut seen = Vec::new();
        let done = self.drive(&mut self.cli(args), b"", |stream| {
            seen.extend(serve(stream, script)?);
            Ok(())
        })?;
        Ok((done, seen))
    }

    /// Run the client against a broker that accepts the credential and answers every
    /// later request from `reply`. For the states the shared script cannot express.
    fn answered(
        &self,
        cmd: &mut Command,
        input: &[u8],
        mut reply: impl FnMut(&Operation) -> Option<Result<ResultBody, Code>>,
    ) -> io::Result<Done> {
        self.drive(cmd, input, |stream| {
            loop {
                let request = match read_request(stream) {
                    Ok(request) => request,
                    Err(err) if matches!(err.kind(), ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset) => {
                        return Ok(());
                    }
                    Err(err) => return Err(err),
                };
                let answer = match request.operation() {
                    Operation::Authenticate { .. } => Ok(ResultBody::Authenticated),
                    // `None` closes the connection without an answer.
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
            }
        })
    }
}

fn bearer() -> String {
    "91".repeat(32)
}

fn ready(names: &[&str]) -> ResultBody {
    ResultBody::Bindings {
        bindings: names
            .iter()
            .map(|name| ((*name).to_owned(), BindingState::Ready))
            .collect(),
    }
}

/// Compare a value with the hand-written shape in the fixture: a list of strings is the
/// set of allowed values, a one-object list describes every element, and a type name
/// stands for itself. An object must have exactly the fixture's keys.
fn conforms(value: &serde_json::Value, shape: &serde_json::Value) -> bool {
    use serde_json::Value;
    match shape {
        Value::String(kind) => match kind.as_str() {
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            "string-or-null" => value.is_string() || value.is_null(),
            _ => false,
        },
        Value::Array(allowed) if allowed.iter().all(Value::is_string) => allowed.contains(value),
        Value::Array(element) => value
            .as_array()
            .is_some_and(|items| items.iter().all(|item| conforms(item, &element[0]))),
        Value::Object(fields) => value.as_object().is_some_and(|object| {
            object.keys().eq(fields.keys()) && fields.iter().all(|(key, shape)| conforms(&object[key], shape))
        }),
        _ => false,
    }
}

fn status_json(done: &Done) -> serde_json::Value {
    let shape: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/status.schema.json")).expect("schema fixture");
    assert_eq!(done.stdout.lines().count(), 1, "one object on one line");
    let value: serde_json::Value = serde_json::from_str(&done.stdout).expect("status --json parses");
    assert!(conforms(&value, &shape), "{value} does not match the schema fixture");
    done.assert_no_value();
    value
}

#[test]
fn every_command_has_help_with_one_example() -> io::Result<()> {
    let setup = Setup::new()?;
    for command in [
        &[][..],
        &["check"],
        &["status"],
        &["setup"],
        &["pair"],
        &["run"],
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
                "oxidevault-cli: invalid environment name\nAn environment name is 1 to 32 characters: lowercase \
                 letters, digits, '-' and '_', starting with a letter or digit.\n",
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
        offline.stdout,
        b"syntax: valid\nbindings: unchecked (offline)\nrequired: stage_token\n"
    );

    // The broker knows only the staging environment. The default one must not answer for it.
    let staging = setup.script(Some("staging"), &[("stage_token", BindingState::Ready)], Ok(()));
    let (done, seen) = setup.scripted(&["check", "--env", "staging"], &staging)?;
    assert_eq!(done.code, Some(0));
    assert_eq!(
        done.stdout,
        "syntax: valid\nstage_token: ready\nrequired: stage_token\n"
    );
    assert_eq!(seen, ["Authenticate", "CheckBindings staging"]);

    let (done, seen) = setup.scripted(&["check"], &staging)?;
    assert_eq!(done.code, Some(3));
    assert_eq!(done.stdout, "syntax: valid\nsynthetic: missing\n");
    assert_eq!(seen, ["Authenticate", "CheckBindings"]);

    let (done, seen) = setup.scripted(&["status", "--json", "--env", "staging"], &staging)?;
    assert_eq!(done.code, Some(0));
    assert_eq!(status_json(&done)["environment"], "staging");
    assert_eq!(seen, ["Authenticate", "CheckBindings staging"]);

    let (done, seen) = setup.scripted(&["setup", "--env", "staging"], &staging)?;
    assert_eq!(done.code, Some(0));
    assert_eq!(
        done.stdout,
        "stage_token: ready\noxidevault-cli run --env staging -- /bin/pwd\n"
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
    assert_eq!(
        done.stdout,
        "desktop: reachable\naccess: enabled\nvault: unlocked\npair: paired\nalias synthetic: ready\n"
    );
    assert!(done.stderr.is_empty());
    assert_eq!(seen, ["Authenticate", "CheckBindings"]);

    let (done, _) = setup.scripted(&["status", "--json"], &all_ready)?;
    assert_eq!(done.code, Some(0));
    assert_eq!(
        done.stdout,
        "{\"desktop\":\"reachable\",\"access\":\"enabled\",\"vault\":\"unlocked\",\"pair\":\"paired\",\
         \"environment\":null,\"aliases\":[{\"name\":\"synthetic\",\"state\":\"ready\"}],\"ready\":true}\n"
    );
    status_json(&done);

    let one_missing = setup.script(None, &[("synthetic", BindingState::Missing)], Ok(()));
    let (done, _) = setup.scripted(&["status", "--json"], &one_missing)?;
    assert_eq!(done.code, Some(3));
    let value = status_json(&done);
    assert_eq!(value["aliases"][0]["state"], "missing");
    assert_eq!(value["ready"], false);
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
        let done = setup.answered(&mut setup.cli(&["status", "--json"]), b"", |_| Some(Err(code)))?;
        assert_eq!(done.code, Some(3));
        let value = status_json(&done);
        assert_eq!(
            (&value["access"], &value["vault"], &value["pair"]),
            (&access.into(), &vault.into(), &"paired".into())
        );
        assert_eq!(value["aliases"][0]["state"], "unchecked");
        assert!(
            done.stderr
                .starts_with(&format!("oxidevault-cli: {message}\nNext step: "))
        );
        let text = setup.answered(&mut setup.cli(&["status"]), b"", |_| Some(Err(code)))?;
        assert_eq!(text.code, Some(3));
        assert_eq!(
            text.stdout,
            format!("desktop: reachable\naccess: {access}\nvault: {vault}\npair: paired\nalias synthetic: unchecked\n")
        );
    }

    // An invalid template is reported as input, and no object is printed.
    fs::write(
        setup.project.join(".env.oxidevault.bad"),
        format!("KEY=prefix{{{{{MARKER}}}}}\n"),
    )?;
    let out = setup.cli(&["status", "--json", "--env", "bad"]).output()?;
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&out.stderr).contains(MARKER));
    Ok(())
}

#[test]
fn an_unreachable_desktop_prints_the_socket_path_and_the_sandbox_hint() -> io::Result<()> {
    let mut setup = Setup::new()?;
    let folder = setup.root.join("ipc");
    let socket = folder.join("broker.sock");
    let next = format!(
        "Next step: open OxideVault and enable local access for the vault.\nLocal access socket: {}\nInside a \
         coding tool's sandbox, allow that socket path in the tool's settings.\n",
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
                format!("oxidevault-cli: desktop unavailable\n{next}")
            );
        }
        // `check` keeps its syntax result and status, and explains on stderr.
        let out = setup.cli(&["check"]).output()?;
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(
            out.stdout,
            b"syntax: valid\nbindings: unchecked (desktop unavailable)\nrequired: synthetic\n"
        );
        assert_eq!(String::from_utf8(out.stderr).expect("UTF-8 diagnostics"), next);

        let out = setup.cli(&["status", "--json"]).output()?;
        assert_eq!(out.status.code(), Some(3));
        let done = Done {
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
        (Code::Locked, 3, "locked", "Next step: unlock the vault in OxideVault"),
        (
            Code::Suspended,
            3,
            "suspended",
            "Next step: resume local access in the Local access screen",
        ),
        (
            Code::Disabled,
            3,
            "disabled",
            "Next step: enable local access in the Local access screen",
        ),
        (
            Code::Busy,
            3,
            "busy",
            "Next step: answer the earlier request in OxideVault",
        ),
        (
            Code::Unavailable,
            3,
            "desktop unavailable",
            "allow that socket path in the tool's settings",
        ),
        (
            Code::Denied,
            4,
            "denied",
            "The request was denied in OxideVault. Next step: run this again",
        ),
        (
            Code::Expired,
            4,
            "expired",
            "The request timed out after 60 seconds. Next step: run this again and answer in OxideVault.",
        ),
        (Code::Cancelled, 4, "cancelled", "Next step: run this again."),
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
            "Next step: correct the project template.",
        ),
        (
            Code::UnsupportedVersion,
            5,
            "unsupported protocol version",
            "The CLI and desktop builds differ. Next step: rebuild or update both so they match.",
        ),
    ] {
        let script = setup.script(None, &[("synthetic", BindingState::Ready)], Err(code));
        let (done, seen) = setup.scripted(&run, &script)?;
        assert_eq!(done.code, Some(status), "{message}");
        assert!(done.stdout.is_empty());
        assert!(
            done.stderr
                .starts_with(&format!("{WAITING}\noxidevault-cli: {message}\n")),
            "{}",
            done.stderr
        );
        assert!(done.stderr.contains(next), "{}", done.stderr);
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
        format!(
            "{WAITING}\noxidevault-cli: missing binding\nNot bound: synthetic.\nNext step: bind them under this \
             project in the Local access screen of OxideVault, or run `oxidevault-cli setup`.\n"
        )
    );
    assert_eq!(seen, ["Authenticate", "Launch", "CheckBindings"]);
    let (done, _) = setup.scripted(&["check"], &unbound)?;
    assert_eq!(done.code, Some(3));
    assert!(
        done.stderr
            .contains("Not bound: synthetic.\nNext step: bind them under this project")
    );

    // A credential the desktop does not know.
    let mut other_pair = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    other_pair.bearer = "a0".repeat(32);
    let (done, _) = setup.scripted(&run, &other_pair)?;
    assert_eq!(done.code, Some(3));
    assert_eq!(
        done.stderr,
        "oxidevault-cli: unpaired\nNext step: run `oxidevault-cli setup` in this folder, or `oxidevault-cli pair`.\n"
    );
    let (done, _) = setup.scripted(&["check"], &other_pair)?;
    assert_eq!(done.code, Some(0));
    assert_eq!(
        done.stdout,
        "syntax: valid\nbindings: unchecked (unpaired)\nrequired: synthetic\n"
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
        "oxidevault-cli: line 2, key KEY: duplicate key\nNext step: correct that line in .env.oxidevault. Each line \
         is KEY=value or KEY={{alias}}.\n"
    );
    fs::remove_file(setup.project.join(".env.oxidevault"))?;
    let out = setup.cli(&run).output()?;
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(out.stderr).expect("UTF-8 diagnostics"),
        "oxidevault-cli: cannot open .env.oxidevault in the working directory\nNext step: run this in the project \
         folder, or create .env.oxidevault there with one line per value, such as API_TOKEN={{api_token}}.\n"
    );
    Ok(())
}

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
    assert_eq!(approved.stderr, format!("{WAITING}\n"));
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
        "second: ready\nfirst: ready\noxidevault-cli run -- /bin/pwd\n"
    );
    assert_eq!(
        done.stderr,
        "The project is shown in the Local access screen of OxideVault. Bind each alias there. Each one is listed \
         here when it is ready. Press Ctrl-C to stop.\nEvery alias is ready. Try:\n"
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
    assert_eq!(done.stdout, "synthetic: ready\noxidevault-cli run -- /bin/pwd\n");
    assert_eq!(
        done.stderr,
        "OxideVault is busy with an earlier request. Next step: answer it in the desktop. This command keeps \
         checking.\nEvery alias is ready. Try:\n"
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
        "oxidevault-cli: missing binding\nNot bound: synthetic.\nNext step: bind them under this project in the \
         Local access screen of OxideVault, or run `oxidevault-cli setup`.\n"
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
    assert_eq!(done.stdout, "oxidevault-cli run -- /bin/pwd\n");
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
            "oxidevault-cli: missing binding\nThis project is not added in OxideVault yet.\nNext step: run \
             `oxidevault-cli setup` again and choose Add in OxideVault, or add the folder in the Local access \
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
        (Code::Unavailable, 3, "desktop unavailable"),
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
            done.stderr
                .contains(&format!("\noxidevault-cli: {message}\nNext step: ")),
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
            .starts_with("oxidevault-cli: locked\nNext step: unlock the vault")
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
            code: terminal.code,
            stdout: fs::read_to_string(setup.project.join("stdout"))?,
            stderr: fs::read_to_string(setup.project.join("stderr"))?,
        })
    };
    let done = cli_output(terminal)?;
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    assert!(!done.stdout.contains("135790") && !done.stderr.contains("135790"));
    // Stdout carries only the alias results and the command to try.
    assert_eq!(done.stdout, "synthetic: ready\noxidevault-cli run -- /bin/pwd\n");
    assert!(done.stderr.starts_with(
        "This terminal is not paired. In OxideVault, open Local access and click \"Pair terminal\" if no pairing \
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
            "oxidevault-cli: denied\nNo pairing window is open for a terminal. Next step: in OxideVault, open Local \
             access and click \"Pair terminal\", then run this again.\n"
        ));
    }
    let done = cli_output(setup.answered(&mut in_terminal("pair"), b"000000\n", |operation| {
        assert!(matches!(operation, Operation::PairBegin { .. }));
        Some(Ok(ResultBody::PairCode { code: "135790".into() }))
    })?)?;
    assert!(!done.stdout.contains("135790") && !done.stderr.contains("135790"));
    assert_eq!(done.code, Some(4));
    assert!(done.stderr.ends_with(
        "oxidevault-cli: cancelled\nThe code did not match. Next step: run this again and type the code shown in \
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
            Operation::Authenticate { .. } => (Ok(ResultBody::Authenticated), false),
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
        "first: ready\nsecond: ready\noxidevault-cli run -- /bin/pwd\n"
    );
    // The project is shown once, on the first connection, and its note is printed once.
    assert_eq!(
        done.stderr,
        "The project is shown in the Local access screen of OxideVault. Bind each alias there. Each one is listed \
         here when it is ready. Press Ctrl-C to stop.\nEvery alias is ready. Try:\n"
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
        "oxidevault-cli: unpaired\nNext step: run `oxidevault-cli setup` in this folder, or `oxidevault-cli pair`.\n"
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
            .contains("\noxidevault-cli: desktop unavailable\nNext step: "),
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
            "oxidevault-cli: desktop unavailable\nNext step: open OxideVault and enable local access for the \
             vault.\nLocal access socket: {}\nInside a coding tool's sandbox, allow that socket path in the tool's \
             settings.\n",
            setup.root.join("ipc/broker.sock").display()
        )),
        "{stderr}"
    );
    Ok(())
}
