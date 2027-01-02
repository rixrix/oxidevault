//! Run the real terminal client against the real desktop screen: guided setup, a second
//! environment and a revoked client.
//!
//! The scripted tests of the terminal client never close a connection the way the desktop
//! does on a policy change. These tests bind through the screen while `setup` is polling.
//!
//! @see docs/specs/310-project-bindings/spec.md [FR-2]
//! @see docs/specs/310-project-bindings/design.md [DES-ADD]
//! @see docs/specs/310-project-bindings/spec.md [FR-4]
//! @see docs/specs/310-project-bindings/design.md [DES-COPY]
#![cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]

use std::fs;
use std::io::{self, BufRead as _, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use oxidevault_app::app::OxideVault;
use oxidevault_app::session::Session;
use oxidevault_app::{actions, prefs};
use oxidevault_core::{Command as VaultCommand, Credentials, EntryEdit, Outcome as VaultOutcome, VaultService};
use sha2::{Digest as _, Sha256};

#[path = "support/access_flow.rs"]
mod access_flow;
#[path = "support/access_ui.rs"]
mod access_ui;
#[path = "support/cli.rs"]
mod cli;
use access_flow::{add_project, bind, confirm, named, shown};
use access_ui::{click, draw, open, wait_for};
use cli::cli_binary;

/// The preferences override is one per process, so the tests here take turns.
static PREFS: std::sync::Mutex<()> = std::sync::Mutex::new(());

const DATABASE: &str = "Synthetic database";
const SERVICE: &str = "Synthetic service";
/// Every field value in the vault. None may reach a terminal stream or the journal.
const VALUES: [&str; 4] = [
    "synthetic-database-user",
    "synthetic-database-value-01",
    "synthetic-service-user",
    "synthetic-service-value-02",
];
const DEFAULT_TEMPLATE: &str =
    "DB_USER={{db_user}}\nDB_PASSWORD={{db_password}}\nAPI_TOKEN={{api_token}}\nPLAIN=synthetic-literal\n";
/// Pause between readiness polls of `setup`. The shipped pause is one second.
const POLL_MS: &str = "100";

struct Desk<'a> {
    temp: tempfile::TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
    root: PathBuf,
    profile: PathBuf,
    cli: PathBuf,
    app: Entity<OxideVault>,
    session: Entity<Session>,
    cx: &'a mut VisualTestContext,
}

fn make_vault(path: &Path) {
    let mut service = VaultService::create(
        path,
        Credentials::password("ov-fixture-password".to_owned().into()),
        "Setup sample",
    )
    .expect("create synthetic vault");
    let VaultOutcome::Tree(root) = service.execute(VaultCommand::Tree).expect("root group") else {
        panic!("missing root group");
    };
    for (title, username, password) in [(DATABASE, VALUES[0], VALUES[1]), (SERVICE, VALUES[2], VALUES[3])] {
        service
            .execute(VaultCommand::CreateEntry {
                group: root.id,
                edit: EntryEdit {
                    title: title.into(),
                    username: username.into(),
                    password: password.to_owned().into(),
                    ..Default::default()
                },
            })
            .expect("add synthetic entry");
    }
    service.execute(VaultCommand::Save).expect("save synthetic vault");
}

/// A clean profile, an unlocked synthetic vault and the local access screen, enabled.
fn desk<'a>(cx: &'a mut TestAppContext) -> Desk<'a> {
    let guard = PREFS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::Builder::new()
        .prefix("ov-e2e-")
        .tempdir_in("/private/tmp")
        .expect("short private temporary directory");
    let root = temp.path().canonicalize().expect("canonical temporary directory");
    let profile = root.join("profile");
    let vault = root.join("vault.kdbx");
    make_vault(&vault);
    prefs::set_file_override(root.join("prefs.conf"));
    let cli = cli_binary(&root);
    let (app, cx) = open(vault, profile.clone(), cx);
    let session = app.read_with(cx, |app, _| app.session()).expect("session");
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(2000.)));
    cx.dispatch_action(actions::LocalAccess);
    assert!(shown("access-status-off", cx));
    click("access-enable", cx);
    assert!(shown("access-status-enabled", cx));
    Desk {
        temp,
        _guard: guard,
        root,
        profile,
        cli,
        app,
        session,
        cx,
    }
}

/// SHA-256 of one field of an entry, read from the open session. Only the digest leaves
/// this function.
fn digest(session: &Entity<Session>, title: &str, password: bool, cx: &mut VisualTestContext) -> String {
    session.update(cx, |s, cx| {
        let id = s
            .results
            .iter()
            .find(|entry| entry.title == title)
            .expect("synthetic entry")
            .id;
        s.select(Some(id), cx);
        let detail = s.detail.as_ref().expect("selected entry");
        let bytes = if password {
            detail.password.as_bytes()
        } else {
            detail.summary.username.as_bytes()
        };
        data_encoding::HEXLOWER.encode(&Sha256::digest(bytes))
    })
}

fn pump(cx: &mut VisualTestContext) {
    cx.background_executor.advance_clock(Duration::from_millis(100));
    draw(cx);
    thread::sleep(Duration::from_millis(10));
}

/// A running terminal client. Its stdout is read line by line as it is written.
struct Running {
    child: Child,
    lines: mpsc::Receiver<String>,
    seen: Vec<String>,
}

struct Ended {
    code: Option<i32>,
    stdout: Vec<String>,
    stderr: String,
}

impl Ended {
    fn assert_no_value(&self) {
        for value in VALUES {
            assert!(
                !self.stderr.contains(value) && self.stdout.iter().all(|line| !line.contains(value)),
                "a field value reached a terminal stream"
            );
        }
    }
}

/// The lines `setup` prints before its first alias row: the terminal, the project, the
/// environment and the table header, each block after a blank line.
fn setup_head(project: &Path, environment: Option<&str>) -> Vec<String> {
    let project = project.canonicalize().expect("synthetic project path");
    let (name, file) = environment.map_or(("default", ".env.oxidevault".to_owned()), |name| {
        (name, format!(".env.oxidevault.{name}"))
    });
    vec![
        String::new(),
        "  This terminal  paired".into(),
        String::new(),
        format!("  Project        {}", project.display()),
        format!("  Environment    {name}  ({file})"),
        String::new(),
        "  Alias          Key            State".into(),
    ]
}

/// One table row of `setup`, written when its alias becomes ready.
fn setup_row(alias: &str, key: &str) -> String {
    format!("  {alias:<15}{key:<15}ready")
}

/// The lines after the last row: the count and the command to try.
fn setup_tail(count: usize, command: &str) -> Vec<String> {
    vec![
        String::new(),
        format!("  {count} of {count} ready."),
        String::new(),
        format!("  Try            {command}"),
    ]
}

impl Running {
    /// Read the next lines and compare each with the expected one.
    fn expect(&mut self, cx: &mut VisualTestContext, expected: &[String]) {
        for line in expected {
            assert_eq!(&self.line(cx), line);
        }
    }

    fn start(command: &mut Command) -> Self {
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start the real terminal client");
        let output = child.stdout.take().expect("piped stdout");
        let (tx, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in io::BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            lines,
            seen: Vec::new(),
        }
    }

    /// Wait for the next stdout line while the desktop keeps serving.
    fn line(&mut self, cx: &mut VisualTestContext) -> String {
        for _ in 0..200 {
            if let Ok(line) = self.lines.try_recv() {
                self.seen.push(line.clone());
                return line;
            }
            if let Some(status) = self.child.try_wait().expect("poll the terminal client") {
                // A line may have been written just before the client exited.
                if let Ok(line) = self.lines.recv_timeout(Duration::from_millis(200)) {
                    self.seen.push(line.clone());
                    return line;
                }
                let mut stderr = String::new();
                if let Some(mut pipe) = self.child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }
                panic!(
                    "the terminal client ended with {:?} after stdout {:?}; stderr: {stderr}",
                    status.code(),
                    self.seen
                );
            }
            pump(cx);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        panic!("no further stdout line after {:?}", self.seen);
    }

    fn finish(mut self, cx: &mut VisualTestContext) -> Ended {
        for _ in 0..200 {
            if self.child.try_wait().expect("poll the terminal client").is_some() {
                let output = self.child.wait_with_output().expect("collect stderr");
                self.seen.extend(self.lines.iter());
                return Ended {
                    code: output.status.code(),
                    stdout: self.seen,
                    stderr: String::from_utf8(output.stderr).expect("UTF-8 guidance"),
                };
            }
            pump(cx);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        panic!("the terminal client did not finish; stdout so far {:?}", self.seen);
    }
}

impl Desk<'_> {
    fn terminal(&self, project: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(&self.cli);
        command
            .current_dir(project)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("OXIDEVAULT_ACCESS_DIR", &self.profile)
            .env("OV_CLI_POLL_MS", POLL_MS)
            .stdin(Stdio::null())
            .args(args);
        command
    }

    /// Pair this profile's terminal with the real `pair` command and the screen's controls.
    fn pair(&mut self) {
        self.pair_as(None);
    }

    /// Pair a terminal session, under its own client label when one is given.
    fn pair_as(&mut self, client: Option<&str>) {
        let mut command = cli::pairing_cli(&self.cli, &self.profile);
        command.current_dir(&self.root).stdin(Stdio::piped());
        if let Some(label) = client {
            command.env("OXIDEVAULT_CLIENT", label);
        }
        let cx = &mut *self.cx;
        // The pairing controls are in the guide until the first pair, then on the Clients tab.
        if !shown("access-pair-label", cx) {
            click("access-tab-clients", cx);
        }
        click("access-pair-label", cx);
        cx.simulate_input("Synthetic build terminal");
        click("access-pair-terminal", cx);
        let mut pairing = Running::start(&mut command);
        let code = pairing
            .line(cx)
            .strip_prefix("Pairing code: ")
            .expect("comparison prompt")
            .to_owned();
        wait_for("pairing-code", cx);
        assert!(
            self.app
                .read_with(cx, |app, cx| app.displayed_pairing_code_matches(&code, cx))
        );
        writeln!(pairing.child.stdin.as_mut().expect("pairing stdin"), "{code}").expect("enter the matching code");
        wait_for("access-allow", cx);
        click("access-allow", cx);
        assert_eq!(pairing.finish(cx).code, Some(0));
    }

    fn project(&self, name: &str) -> PathBuf {
        let folder = self.root.join(name);
        fs::create_dir(&folder).expect("project folder");
        fs::write(folder.join(".env.oxidevault"), DEFAULT_TEMPLATE).expect("synthetic template");
        folder
    }

    /// Run `setup` for the default environment: confirm the project card, bind the three
    /// aliases across two entries and read each result as the client reports it.
    fn setup_default(&mut self, project: &Path) -> Ended {
        let mut setup = Running::start(&mut self.terminal(project, &["setup"]));
        let cx = &mut *self.cx;
        wait_for("project-request-0", cx);
        click("project-request-add-0", cx);
        for alias in ["db_user", "db_password", "api_token"] {
            assert!(shown(named(format!("alias-state-{alias}-not-bound")), cx), "{alias}");
        }
        // The alias comes from the template. Only an entry title is typed.
        for (alias, key, title, field) in [
            ("db_user", "DB_USER", DATABASE, "UserName"),
            ("db_password", "DB_PASSWORD", DATABASE, "Password"),
            ("api_token", "API_TOKEN", SERVICE, "Password"),
        ] {
            bind(alias, title, field, cx);
            if alias == "db_user" {
                setup.expect(cx, &setup_head(project, None));
            }
            assert_eq!(setup.line(cx), setup_row(alias, key));
        }
        setup.expect(cx, &setup_tail(3, "oxidevault-cli run -- /bin/pwd"));
        setup.finish(cx)
    }

    /// A child that checks its own environment against digests and writes only `ok`.
    /// `expected` pairs a key with the digest of its value, or with `-` for a key that
    /// must be absent.
    fn verifier(&self, project: &Path) -> PathBuf {
        let script = project.join("verify.py");
        fs::write(
            &script,
            "import hashlib, os, pathlib, sys\n\
             for pair in sys.argv[2:]:\n\
             \x20   key, want = pair.split(':')\n\
             \x20   if want == '-':\n\
             \x20       assert key not in os.environ\n\
             \x20   else:\n\
             \x20       assert hashlib.sha256(os.environ[key].encode()).hexdigest() == want\n\
             pathlib.Path(sys.argv[1]).write_text('ok')\n\
             sys.exit(29)\n",
        )
        .expect("write the synthetic child");
        script
    }

    fn run(&self, project: &Path, environment: Option<&str>, sentinel: &str, expected: &[(&str, &str)]) -> Running {
        let mut args = vec!["run"];
        if let Some(name) = environment {
            args.extend(["--env", name]);
        }
        args.extend(["--", "/usr/bin/python3", "verify.py", sentinel]);
        let mut command = self.terminal(project, &args);
        command.args(expected.iter().map(|(key, want)| format!("{key}:{want}")));
        Running::start(&mut command)
    }

    fn journal(&self) -> String {
        fs::read_to_string(self.profile.join("policy.log")).expect("local access journal")
    }

    /// Run requests in the journal's latest state, oldest first: environment and outcome.
    fn launches(&self) -> Vec<(Option<String>, String)> {
        let text = self.journal();
        let state: serde_json::Value =
            serde_json::from_str(text.lines().last().expect("saved state")).expect("valid local state");
        state["events"]
            .as_array()
            .expect("recorded events")
            .iter()
            .filter(|event| event["admin"].is_null() && !event["binding_ids"].as_array().is_none_or(Vec::is_empty))
            .map(|event| {
                (
                    event["environment"].as_str().map(str::to_owned),
                    event["outcome"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    }
}

#[gpui::test]
fn setup_reports_each_alias_as_it_is_bound_then_status_and_run_work(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.pair();
    let project = desk.project("sample-project");
    let user = digest(&desk.session, DATABASE, false, desk.cx);
    let password = digest(&desk.session, DATABASE, true, desk.cx);
    let token = digest(&desk.session, SERVICE, true, desk.cx);

    let setup = desk.setup_default(&project);
    assert_eq!(setup.code, Some(0), "{}", setup.stderr);
    let mut expected = setup_head(&project, None);
    expected.extend([
        setup_row("db_user", "DB_USER"),
        setup_row("db_password", "DB_PASSWORD"),
        setup_row("api_token", "API_TOKEN"),
    ]);
    expected.extend(setup_tail(3, "oxidevault-cli run -- /bin/pwd"));
    assert_eq!(setup.stdout, expected);
    assert!(
        setup
            .stderr
            .starts_with("The project is shown in the Local access screen")
    );
    assert!(setup.stderr.ends_with("Every alias is ready.\n"));
    setup.assert_no_value();
    assert!(shown("project-run-line", desk.cx));

    // Execute the exact example setup gave the user, using the freshly paired CLI.
    let example = setup.stdout.last().expect("setup run example");
    let mut words = example
        .strip_prefix("  Try            ")
        .expect("the example line")
        .split_ascii_whitespace();
    assert_eq!(words.next(), Some("oxidevault-cli"));
    let args: Vec<_> = words.collect();
    let child = Running::start(&mut desk.terminal(&project, &args));
    wait_for("access-allow", desk.cx);
    click("access-allow", desk.cx);
    let result = child.finish(desk.cx);
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(result.stdout, [project.to_str().expect("synthetic project path")]);
    result.assert_no_value();

    // Status: one JSON object that says ready and holds names and states only.
    let status = Running::start(&mut desk.terminal(&project, &["status", "--json"])).finish(desk.cx);
    assert_eq!(status.code, Some(0), "{}", status.stderr);
    assert_eq!(status.stdout.len(), 1);
    let facts: serde_json::Value = serde_json::from_str(&status.stdout[0]).expect("status --json parses");
    assert_eq!(facts["ready"], true);
    assert_eq!(
        (&facts["desktop"], &facts["access"], &facts["vault"], &facts["pair"]),
        (
            &"reachable".into(),
            &"enabled".into(),
            &"unlocked".into(),
            &"paired".into()
        )
    );
    assert!(facts["environment"].is_null());
    let aliases: Vec<_> = facts["aliases"]
        .as_array()
        .expect("alias list")
        .iter()
        .map(|alias| (alias["name"].as_str(), alias["state"].as_str()))
        .collect();
    assert_eq!(
        aliases,
        [
            (Some("api_token"), Some("ready")),
            (Some("db_password"), Some("ready")),
            (Some("db_user"), Some("ready"))
        ]
    );
    status.assert_no_value();

    // An approved run: the child compares each value with its digest and writes `ok`.
    let _ = desk.verifier(&project);
    let expected = [
        ("DB_USER", user.as_str()),
        ("DB_PASSWORD", password.as_str()),
        ("API_TOKEN", token.as_str()),
    ];
    let allowed = desk.run(&project, None, "allowed", &expected);
    wait_for("access-allow", desk.cx);
    assert!(shown("approval-environment", desk.cx) && shown("approval-value-2", desk.cx));
    click("access-allow", desk.cx);
    let allowed = allowed.finish(desk.cx);
    assert_eq!(allowed.code, Some(29), "{}", allowed.stderr);
    assert_eq!(fs::read(project.join("allowed")).expect("sentinel"), b"ok");
    allowed.assert_no_value();

    // A denied run ends with status 4 and its child never starts.
    let denied = desk.run(&project, None, "denied", &expected);
    wait_for("access-deny", desk.cx);
    click("access-deny", desk.cx);
    let denied = denied.finish(desk.cx);
    assert_eq!(denied.code, Some(4), "{}", denied.stderr);
    assert!(denied.stderr.contains("oxidevault-cli: denied\n"));
    assert!(!project.join("denied").exists());
    denied.assert_no_value();

    let journal = desk.journal();
    for value in VALUES {
        assert!(!journal.contains(value), "no field value reaches the journal");
    }
    click("access-disable", desk.cx);
    drop(desk.temp);
}

#[gpui::test]
fn a_staging_run_asks_again_and_receives_its_own_environments_value(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.pair();
    let project = desk.project("staged-project");
    let user = digest(&desk.session, DATABASE, false, desk.cx);
    let password = digest(&desk.session, DATABASE, true, desk.cx);
    let token = digest(&desk.session, SERVICE, true, desk.cx);
    assert_ne!(password, token, "the two environments bind different values");
    assert_eq!(desk.setup_default(&project).code, Some(0));

    // The same alias name in a second environment, bound there to the other entry.
    fs::write(project.join(".env.oxidevault.staging"), "API_TOKEN={{api_token}}\n").expect("staging template");
    let mut setup = Running::start(&mut desk.terminal(&project, &["setup", "--env", "staging"]));
    wait_for("project-request-0", desk.cx);
    click("project-request-add-0", desk.cx);
    assert!(shown("alias-state-api_token-not-bound", desk.cx));
    assert!(!shown("alias-row-1", desk.cx), "staging declares one alias");
    bind("api_token", DATABASE, "Password", desk.cx);
    let mut expected = setup_head(&project, Some("staging"));
    expected.push(setup_row("api_token", "API_TOKEN"));
    expected.extend(setup_tail(1, "oxidevault-cli run --env staging -- /bin/pwd"));
    setup.expect(desk.cx, &expected);
    let setup = setup.finish(desk.cx);
    assert_eq!(setup.code, Some(0), "{}", setup.stderr);
    assert_eq!(setup.stdout, expected, "each line once");
    setup.assert_no_value();

    let _ = desk.verifier(&project);
    // The default environment still releases the first entry's value for the alias.
    let default = desk.run(
        &project,
        None,
        "default-ran",
        &[
            ("DB_USER", user.as_str()),
            ("DB_PASSWORD", password.as_str()),
            ("API_TOKEN", token.as_str()),
        ],
    );
    wait_for("access-allow", desk.cx);
    click("access-allow", desk.cx);
    let default = default.finish(desk.cx);
    assert_eq!(default.code, Some(29), "{}", default.stderr);
    assert_eq!(fs::read(project.join("default-ran")).expect("sentinel"), b"ok");
    assert!(!shown("access-pending", desk.cx), "the approval was used");
    let before = desk.launches();
    assert_eq!(before.last().map(|(environment, _)| environment.as_deref()), Some(None));

    // The approval above does not cover staging: a new card appears and names it.
    let staging = desk.run(
        &project,
        Some("staging"),
        "staging-ran",
        &[("API_TOKEN", password.as_str()), ("DB_USER", "-"), ("DB_PASSWORD", "-")],
    );
    wait_for("access-allow", desk.cx);
    assert!(shown("approval-environment", desk.cx));
    assert!(shown("approval-value-0", desk.cx) && !shown("approval-value-1", desk.cx));
    assert!(!project.join("staging-ran").exists(), "nothing ran before approval");
    click("access-allow", desk.cx);
    let staging = staging.finish(desk.cx);
    assert_eq!(staging.code, Some(29), "{}", staging.stderr);
    assert_eq!(fs::read(project.join("staging-ran")).expect("sentinel"), b"ok");
    staging.assert_no_value();
    let after = desk.launches();
    assert_eq!(after.len(), before.len() + 1, "staging was its own request");
    assert_eq!(
        after.last().map(|(environment, _)| environment.as_deref()),
        Some(Some("staging"))
    );

    let journal = desk.journal();
    for value in VALUES {
        assert!(!journal.contains(value), "no field value reaches the journal");
    }
    click("access-disable", desk.cx);
    drop(desk.temp);
}

/// Git without the user's or the system's configuration.
fn git(folder: &Path, args: &[&str]) {
    let done = Command::new("/usr/bin/git")
        .current_dir(folder)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", folder)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["-c", "user.name=Synthetic", "-c", "user.email=synthetic@example.com"])
        .args(args)
        .output()
        .expect("run git");
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
}

/// `describe` in both output modes, checked against the walkthrough project's four keys.
/// `state` is that of each vault-backed key. The literal is always ready.
fn assert_describes_sample(desk: &mut Desk<'_>, folder: &Path, state: &str) {
    const KEYS: [(&str, Option<&str>, &str); 4] = [
        ("APP_MODE", None, "Which mode the sample project runs in"),
        ("DEMO_TOKEN", Some("demo_value"), "Token for the example service"),
        ("DEMO_USER", Some("demo_user"), "User name for the example service"),
        ("MAIL_TOKEN", Some("mail_value"), "Token for the example mail service"),
    ];
    let text = Running::start(&mut desk.terminal(folder, &["describe"])).finish(desk.cx);
    assert_eq!(text.code, Some(0), "{}", text.stderr);
    text.assert_no_value();
    let words = |line: &str| line.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let shown = if state == "ready" { "ready" } else { "not bound" };
    let mut expected = vec![words("Key Kind Alias State Purpose")];
    expected.extend(KEYS.iter().map(|(key, alias, purpose)| match alias {
        Some(alias) => words(&format!("{key} vault {alias} {shown} {purpose}")),
        None => words(&format!("{key} literal - ready {purpose}")),
    }));
    let rows: Vec<_> = text
        .stdout
        .iter()
        .filter(|line| !line.is_empty())
        .map(|line| words(line))
        .collect();
    assert_eq!(rows, expected);

    let json = Running::start(&mut desk.terminal(folder, &["describe", "--json"])).finish(desk.cx);
    assert_eq!((json.code, json.stdout.len()), (Some(0), 1), "{}", json.stderr);
    json.assert_no_value();
    let keys: Vec<_> = KEYS
        .iter()
        .map(|(key, alias, purpose)| match alias {
            Some(alias) => {
                serde_json::json!({"name": key, "kind": "vault", "alias": alias, "purpose": purpose, "state": state})
            }
            None => serde_json::json!({"name": key, "kind": "literal", "purpose": purpose, "state": "ready"}),
        })
        .collect();
    let document: serde_json::Value = serde_json::from_str(&json.stdout[0]).expect("describe --json parses");
    assert_eq!(
        document,
        serde_json::json!({"project": folder, "environment": null, "keys": keys, "error": null, "next_step": null})
    );
    for stream in [text.stdout.concat(), text.stderr, json.stdout.concat(), json.stderr] {
        assert!(
            !stream.contains(DATABASE) && !stream.contains(SERVICE),
            "no entry title"
        );
        assert!(!stream.contains("local\""), "no literal");
    }
}

// @see docs/specs/310-project-bindings/spec.md [FR-2]
// @see docs/specs/310-project-bindings/design.md [DES-ADD]
/// The walkthrough project in a repository with a second linked worktree. Both hold the
/// same committed template, and each folder is ready only after it was bound itself.
#[gpui::test]
fn describe_lists_the_sample_project_and_each_linked_worktree_is_bound_on_its_own(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.pair();
    let (main, second) = (desk.root.join("storefront"), desk.root.join("second"));
    fs::create_dir(&main).expect("project folder");
    fs::write(
        main.join(".env.oxidevault"),
        include_str!("../../../fixtures/local-access/.env.oxidevault"),
    )
    .expect("sample template");
    git(&main, &["init", "--quiet"]);
    git(&main, &["add", ".env.oxidevault"]);
    git(&main, &["commit", "--quiet", "--message", "sample"]);
    let target = second.to_str().expect("test path");
    git(&main, &["worktree", "add", "--quiet", "-b", "second", target]);
    assert!(second.join(".git").is_file(), "a linked worktree");

    let bind_all = |cx: &mut VisualTestContext| {
        bind("demo_user", DATABASE, "UserName", cx);
        bind("demo_value", DATABASE, "Password", cx);
        bind("mail_value", SERVICE, "Password", cx);
    };
    assert_describes_sample(&mut desk, &main, "missing");
    click("access-tab-projects", desk.cx);
    add_project(&main, None, desk.cx);
    assert_describes_sample(&mut desk, &main, "missing");
    bind_all(desk.cx);
    assert_describes_sample(&mut desk, &main, "ready");
    // The first folder's bindings do not reach the second one, not even once it is added.
    assert_describes_sample(&mut desk, &second, "missing");
    click("project-back", desk.cx);
    add_project(&second, None, desk.cx);
    assert_describes_sample(&mut desk, &second, "missing");
    bind_all(desk.cx);
    assert_describes_sample(&mut desk, &second, "ready");
    assert_describes_sample(&mut desk, &main, "ready");

    assert!(!shown("access-pending", desk.cx), "describe asks for no approval");
    assert!(desk.launches().is_empty(), "nothing was released");
    let journal = desk.journal();
    assert!(VALUES.iter().all(|value| !journal.contains(value)));
    click("access-disable", desk.cx);
    drop(desk.temp);
}

/// The desktop serves a bounded number of requests on one connection. A person may leave
/// `setup` waiting for longer than that before binding anything.
#[gpui::test]
fn setup_keeps_waiting_past_the_request_limit_of_one_connection(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.pair();
    let project = desk.project("patient-project");
    fs::write(project.join(".env.oxidevault"), "API_TOKEN={{api_token}}\n").expect("synthetic template");
    let mut command = desk.terminal(&project, &["setup"]);
    command.env("OV_CLI_POLL_MS", "1");
    let mut setup = Running::start(&mut command);
    wait_for("project-request-0", desk.cx);
    click("project-request-add-0", desk.cx);
    // Each pass lets the desktop answer the polls that arrived since the last one.
    for _ in 0..200 {
        pump(desk.cx);
    }
    assert!(
        setup.child.try_wait().expect("poll the terminal client").is_none(),
        "setup is still waiting"
    );
    bind("api_token", SERVICE, "Password", desk.cx);
    let mut expected = setup_head(&project, None);
    expected.push(setup_row("api_token", "API_TOKEN"));
    setup.expect(desk.cx, &expected);
    let setup = setup.finish(desk.cx);
    assert_eq!(setup.code, Some(0), "{}", setup.stderr);
    expected.extend(setup_tail(1, "oxidevault-cli run -- /bin/pwd"));
    assert_eq!(setup.stdout, expected);
    click("access-disable", desk.cx);
    drop(desk.temp);
}

/// A second desktop in this process on the same profile, unlocked on its own vault copy.
fn second_desktop(
    vault: PathBuf,
    profile: PathBuf,
    cx: &mut VisualTestContext,
) -> (Entity<OxideVault>, &'static mut VisualTestContext) {
    let mut opened = None;
    let window = cx.add_window(|window, cx| {
        let app = cx.new(|cx| OxideVault::with_access_root(Some(vault), profile, window, cx));
        opened = Some(app.clone());
        gpui_component::Root::new(app, window, cx)
    });
    let other = VisualTestContext::from_window(window.into(), cx).into_mut();
    other.run_until_parked();
    other.simulate_input("ov-fixture-password");
    other.simulate_keystrokes("enter");
    other.run_until_parked();
    let app = opened.expect("second desktop");
    assert!(app.read_with(other, |app, _| app.session().is_some()));
    (app, other)
}

#[gpui::test]
fn a_second_desktop_is_refused_and_a_revoked_terminal_is_told_to_pair(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.pair();
    let project = desk.project("revoked-project");
    let _ = desk.verifier(&project);

    // One writer per profile: a second desktop cannot enable local access on it, and the
    // first keeps serving.
    let copy = desk.root.join("second.kdbx");
    fs::copy(desk.root.join("vault.kdbx"), &copy).expect("second synthetic vault");
    let (second, other) = second_desktop(copy, desk.profile.clone(), desk.cx);
    other.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(2000.)));
    other.dispatch_action(actions::LocalAccess);
    click("access-enable", other);
    assert!(shown("access-status-off", other) && shown("access-notice-failed", other));
    let (text, failed) = second.read_with(other, OxideVault::access_notice).expect("a notice");
    assert_eq!(
        (text.as_str(), failed),
        (
            "Could not turn on local access for this vault. Could not open local endpoint: address in use",
            true
        )
    );
    let status = Running::start(&mut desk.terminal(&project, &["status"])).finish(desk.cx);
    assert_eq!(status.code, Some(3), "{}", status.stderr);
    assert_eq!(
        status.stdout[..5],
        [
            "",
            "  Desktop        reachable",
            "  Local access   on",
            "  Vault          unlocked",
            "  This terminal  paired"
        ],
        "the first desktop still answers"
    );

    // Revoke through the screen, with its confirmation.
    click("access-tab-clients", desk.cx);
    assert!(shown("client-role-0-terminal", desk.cx));
    confirm("access-revoke-0", desk.cx);
    assert!(shown("clients-empty", desk.cx));
    assert!(desk.journal().contains("\"revoke\""));

    let status = Running::start(&mut desk.terminal(&project, &["status"])).finish(desk.cx);
    assert_eq!(status.code, Some(3));
    assert_eq!(
        status.stdout[..5],
        [
            "",
            "  Desktop        reachable",
            "  Local access   unknown",
            "  Vault          unknown",
            "  This terminal  not paired"
        ]
    );
    assert_eq!(
        status.stderr,
        "oxidevault-cli: unpaired\nNext: run `oxidevault-cli setup` in this folder, or `oxidevault-cli pair`.\n"
    );
    let json = Running::start(&mut desk.terminal(&project, &["status", "--json"])).finish(desk.cx);
    assert_eq!(json.code, Some(3));
    let facts: serde_json::Value = serde_json::from_str(&json.stdout[0]).expect("status --json parses");
    assert_eq!((&facts["pair"], &facts["ready"]), (&"unpaired".into(), &false.into()));

    let run = desk.run(&project, None, "revoked-ran", &[]);
    let run = run.finish(desk.cx);
    assert_eq!(run.code, Some(3));
    assert_eq!(
        run.stderr,
        "oxidevault-cli: unpaired\nNext: run `oxidevault-cli setup` in this folder, or `oxidevault-cli pair`.\n"
    );
    assert!(
        !shown("access-pending", desk.cx),
        "a revoked terminal reaches no approval card"
    );
    assert!(!project.join("revoked-ran").exists());
    click("access-disable", desk.cx);
    drop(desk.temp);
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-3]
// @see docs/specs/400-cli-and-terminal/design.md [DES-PAIR]
/// Two sessions, each under its own client label, run `setup` in two new folders at the
/// same time. Each is its own client, so neither is told to wait for the other's request.
#[gpui::test]
fn two_labelled_sessions_run_setup_at_once_and_neither_waits_on_the_other(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.pair_as(Some("editor-1"));
    desk.pair_as(Some("editor-2"));
    for label in ["editor-1", "editor-2"] {
        assert!(desk.profile.join("clients").join(label).join("terminal.pair").is_file());
    }
    assert!(!desk.profile.join("terminal.pair").exists());
    click("access-tab-projects", desk.cx);
    let folders = [desk.project("first-project"), desk.project("second-project")];
    let mut sessions = Vec::new();
    for (index, (folder, label)) in folders.iter().zip(["editor-1", "editor-2"]).enumerate() {
        fs::write(folder.join(".env.oxidevault"), "API_TOKEN={{api_token}}\n").expect("synthetic template");
        let mut command = desk.terminal(folder, &["setup"]);
        command.env("OXIDEVAULT_CLIENT", label);
        sessions.push(Running::start(&mut command));
        // The desktop holds both requests at once. The first to arrive has its card.
        wait_for("project-request-0", desk.cx);
        for _ in 0..200 {
            if desk.app.read_with(desk.cx, OxideVault::access_pending_approvals) == index + 1 {
                break;
            }
            pump(desk.cx);
        }
        assert_eq!(
            desk.app.read_with(desk.cx, OxideVault::access_pending_approvals),
            index + 1,
            "each session's request waits beside the other's"
        );
    }
    for ((folder, mut setup), label) in folders.iter().zip(sessions).zip(["editor-1", "editor-2"]) {
        click("access-tab-projects", desk.cx);
        wait_for("project-request-0", desk.cx);
        click("project-request-add-0", desk.cx);
        bind("api_token", SERVICE, "Password", desk.cx);
        let mut expected = setup_head(folder, None);
        // Each session reports the client it is paired as.
        expected[1] = format!("  This terminal  paired as \"{label}\"");
        expected.push(setup_row("api_token", "API_TOKEN"));
        setup.expect(desk.cx, &expected);
        let setup = setup.finish(desk.cx);
        assert_eq!(setup.code, Some(0), "{}", setup.stderr);
        assert!(!setup.stderr.contains("busy"), "{}", setup.stderr);
        setup.assert_no_value();
        click("project-back", desk.cx);
    }
    let journal = desk.journal();
    for value in VALUES {
        assert!(!journal.contains(value), "no field value reaches the journal");
    }
    click("access-disable", desk.cx);
    drop(desk.temp);
}

// @see docs/specs/310-project-bindings/spec.md [FR-4]
// @see docs/specs/310-project-bindings/design.md [DES-COPY]
/// The two clicks belong to different tickets. Only the second can make the real
/// setup client ready, and removing a stale destination leaves the source alone.
#[gpui::test]
fn setup_copies_only_after_separate_worktree_consent(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.pair();
    let main = desk.project("main");
    let other = desk.root.join("other");
    git(&main, &["init", "--quiet", "-b", "main"]);
    // Older system Git needs an existing commit to create a linked checkout.
    git(&main, &["commit", "--quiet", "--allow-empty", "-m", "fixture"]);
    let target = other.to_str().expect("fixture path");
    git(&main, &["worktree", "add", "-b", "topic", target]);
    fs::copy(main.join(".env.oxidevault"), other.join(".env.oxidevault")).unwrap();
    let initial = desk.setup_default(&main);
    assert_eq!(initial.code, Some(0));
    initial.assert_no_value();

    let mut setup = Running::start(&mut desk.terminal(&other, &["setup"]));
    wait_for("project-request-0", desk.cx);
    click("project-request-add-0", desk.cx);
    assert!(shown("alias-state-db_user-not-bound", desk.cx));
    assert!(shown("project-request-0", desk.cx));
    assert!(setup.child.try_wait().expect("poll setup").is_none());
    click("project-request-add-0", desk.cx);
    let result = setup.finish(desk.cx);
    result.assert_no_value();
    assert_eq!(result.code, Some(0));
    assert!(result.stderr.ends_with("Every alias is ready.\n"));
    assert!(!shown("project-request-0", desk.cx));
    for alias in ["db_user", "db_password", "api_token"] {
        assert!(shown(named(format!("alias-state-{alias}-ready")), desk.cx));
    }

    fs::rename(&other, desk.root.join("moved")).unwrap();
    click("access-tab-projects", desk.cx);
    assert!(shown("project-state-folder-moved-or-missing", desk.cx));
    click("project-remove", desk.cx);
    click("access-confirm-cancel", desk.cx);
    assert!(shown("project-state-folder-moved-or-missing", desk.cx));
    confirm("project-remove", desk.cx);
    let source = Running::start(&mut desk.terminal(&main, &["status", "--json"])).finish(desk.cx);
    source.assert_no_value();
    assert_eq!(source.code, Some(0));
    let facts: serde_json::Value = serde_json::from_str(&source.stdout[0]).expect("source status");
    assert_eq!(facts["ready"], true);
    click("access-disable", desk.cx);
    assert!(shown("access-status-off", desk.cx));
}
