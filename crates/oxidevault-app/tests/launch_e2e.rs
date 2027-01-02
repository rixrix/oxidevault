//! Launch a child through the real terminal client and the real desktop screen, and check
//! the environment, the terminal and the exit status the child receives.
//!
//! The child's environment is the documented baseline plus the template's keys. The
//! probes under `tests/probes/` record key names and compare values by digest, so no
//! value reaches a file, a stream or this test's output.
//!
//! @see docs/specs/400-cli-and-terminal/spec.md [FR-5]
//! @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
//! @see docs/specs/320-approvals/spec.md [FR-2]
//! @see docs/specs/320-approvals/design.md [DES-RELEASE]
#![cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]

use std::collections::BTreeSet;
use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext};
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
use access_flow::{add_project, bind, shown};
use access_ui::{click, draw, open, wait_for};
use cli::cli_binary;

/// The preferences override is one per process, so the tests here take turns.
static PREFS: std::sync::Mutex<()> = std::sync::Mutex::new(());

const ENTRY: &str = "Synthetic service";
/// Every field value in the vault. None may reach a terminal stream, a file or the journal.
const VALUES: [&str; 2] = ["synthetic-service-user", "synthetic-service-value-07"];
const LITERAL: &str = "synthetic-literal-19";
const TEMPLATE: &str = "API_USER={{api_user}}\nAPI_TOKEN={{api_token}}\nPLAIN=synthetic-literal-19\n";
const TEMPLATE_KEYS: [&str; 3] = ["API_USER", "API_TOKEN", "PLAIN"];
/// The documented search path of every child.
const CHILD_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
/// The caller variables a child may keep.
const BASELINE: [&str; 6] = ["HOME", "TMPDIR", "TERM", "LANG", "LC_ALL", "LC_CTYPE"];
/// Set in the caller, never wanted in a child: a credential of another tool, runtime
/// startup settings and the client's own setting.
const CALLER_ONLY: [&str; 4] = [
    "OV_TEST_UNRELATED_TOKEN",
    "NODE_OPTIONS",
    "PYTHONSTARTUP",
    "OXIDEVAULT_ACCESS_DIR",
];
const UNRELATED: &str = "synthetic-unrelated-credential-55";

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
        "Launch sample",
    )
    .expect("create synthetic vault");
    let VaultOutcome::Tree(root) = service.execute(VaultCommand::Tree).expect("root group") else {
        panic!("missing root group");
    };
    service
        .execute(VaultCommand::CreateEntry {
            group: root.id,
            edit: EntryEdit {
                title: ENTRY.into(),
                username: VALUES[0].into(),
                password: VALUES[1].to_owned().into(),
                ..Default::default()
            },
        })
        .expect("add synthetic entry");
    service.execute(VaultCommand::Save).expect("save synthetic vault");
}

fn probe(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/probes")
        .join(name)
        .to_str()
        .expect("UTF-8 checkout path")
        .to_owned()
}

fn pump(cx: &mut VisualTestContext) {
    cx.background_executor.advance_clock(Duration::from_millis(100));
    draw(cx);
    thread::sleep(Duration::from_millis(10));
}

/// Keep the desktop serving until `done` holds.
fn until(what: &str, cx: &mut VisualTestContext, mut done: impl FnMut() -> bool) {
    for _ in 0..1500 {
        if done() {
            return;
        }
        pump(cx);
    }
    panic!("timed out waiting for {what}");
}

struct Ended {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Ended {
    fn assert_no_value(&self) {
        for value in VALUES.iter().chain(&[LITERAL, UNRELATED]) {
            assert!(
                !self.stderr.contains(value) && !self.stdout.contains(value),
                "a value reached a terminal stream"
            );
        }
    }
}

fn finish(mut child: Child, cx: &mut VisualTestContext) -> Ended {
    let mut ended = false;
    until("the caller to end", cx, || {
        ended = child.try_wait().expect("poll the caller").is_some();
        ended
    });
    let output = child.wait_with_output().expect("collect output");
    Ended {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn lines(path: &Path) -> BTreeSet<String> {
    fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("{}: {err}", path.display()))
        .lines()
        .map(str::to_owned)
        .collect()
}

impl<'a> Desk<'a> {
    /// A clean profile, an unlocked synthetic vault and the local access screen, enabled.
    fn new(cx: &'a mut TestAppContext) -> Self {
        let guard = PREFS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let temp = tempfile::Builder::new()
            .prefix("ov-run-")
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
        click("access-enable", cx);
        assert!(shown("access-status-enabled", cx));
        Self {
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

    /// The environment a person's shell might have: part of the baseline, a search path
    /// of its own, a credential of another tool and runtime startup settings.
    fn caller(&self, command: &mut Command, baseline: &[&str]) {
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("OXIDEVAULT_ACCESS_DIR", &self.profile)
            .env("OV_TEST_UNRELATED_TOKEN", UNRELATED)
            .env("NODE_OPTIONS", "--require=/synthetic/absent/startup.js")
            .env("PYTHONSTARTUP", "/synthetic/absent/startup.py");
        for key in baseline {
            let value = match *key {
                "HOME" | "TMPDIR" => self.root.to_str().expect("UTF-8 temporary path"),
                "TERM" => "vt100",
                _ => "en_US.UTF-8",
            };
            command.env(key, value);
        }
    }

    /// Pair this profile's terminal with the real `pair` command and the screen's controls.
    fn pair(&mut self) {
        let mut command = cli::pairing_cli(&self.cli, &self.profile);
        command.current_dir(&self.root);
        let cx = &mut *self.cx;
        click("access-pair-label", cx);
        cx.simulate_input("Synthetic launch terminal");
        click("access-pair-terminal", cx);
        let mut pairing = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start the real terminal client");
        wait_for("pairing-code", cx);
        // The client prints the code and a line feed, then waits for the typed code.
        let mut shown_code = Vec::new();
        let mut output = pairing.stdout.take().expect("piped stdout");
        let mut byte = [0_u8];
        while output.read(&mut byte).expect("read the comparison prompt") == 1 && byte[0] != b'\n' {
            shown_code.push(byte[0]);
        }
        let line = String::from_utf8(shown_code).expect("UTF-8 prompt");
        let code = line
            .trim_end()
            .strip_prefix("Pairing code: ")
            .expect("comparison prompt")
            .to_owned();
        assert!(
            self.app
                .read_with(cx, |app, cx| app.displayed_pairing_code_matches(&code, cx))
        );
        writeln!(pairing.stdin.as_mut().expect("pairing stdin"), "{code}").expect("enter the matching code");
        wait_for("access-allow", cx);
        click("access-allow", cx);
        pairing.stdout = Some(output);
        assert_eq!(finish(pairing, cx).code, Some(0));
    }

    /// A project whose two aliases are bound to the synthetic entry through the screen.
    fn project(&mut self) -> PathBuf {
        let folder = self.root.join("project");
        fs::create_dir(&folder).expect("project folder");
        fs::create_dir(folder.join("record")).expect("record folder");
        fs::write(folder.join(".env.oxidevault"), TEMPLATE).expect("synthetic template");
        add_project(&folder, None, self.cx);
        bind("api_user", ENTRY, "UserName", self.cx);
        bind("api_token", ENTRY, "Password", self.cx);
        folder
    }

    /// SHA-256 of the entry's user name and password. Only digests leave this function.
    fn digests(&mut self) -> (String, String) {
        self.session.update(self.cx, |s, cx| {
            let id = s
                .results
                .iter()
                .find(|entry| entry.title == ENTRY)
                .expect("synthetic entry")
                .id;
            s.select(Some(id), cx);
            let detail = s.detail.as_ref().expect("selected entry");
            let hex = |bytes: &[u8]| data_encoding::HEXLOWER.encode(&Sha256::digest(bytes));
            (hex(detail.summary.username.as_bytes()), hex(detail.password.as_bytes()))
        })
    }

    /// What the caller probe recorded: its key names before and after, and whether its
    /// whole environment was the same afterwards.
    fn assert_caller_unchanged(&self, project: &Path, baseline: &[&str]) {
        let record = project.join("record");
        let before = lines(&record.join("caller-keys-before"));
        assert_eq!(before, lines(&record.join("caller-keys-after")));
        assert!(
            record.join("caller-unchanged").exists(),
            "the caller kept every name and value"
        );
        for key in CALLER_ONLY.iter().chain(baseline).chain(&["PATH"]) {
            assert!(before.contains(*key), "the caller still has {key}");
        }
        for key in TEMPLATE_KEYS {
            assert!(!before.contains(key), "{key} never reaches the caller");
        }
    }

    fn end(self) {
        let journal = fs::read_to_string(self.profile.join("policy.log")).expect("local access journal");
        for value in VALUES.iter().chain(&[LITERAL, UNRELATED]) {
            assert!(!journal.contains(value), "no value reaches the journal");
        }
        click("access-disable", self.cx);
        drop(self.temp);
    }
}

#[gpui::test]
fn an_approved_child_receives_the_baseline_and_the_template_keys_and_the_caller_is_unchanged(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    desk.pair();
    let project = desk.project();
    // TERM, LC_ALL and LC_CTYPE are absent in this caller, so they are absent in the child.
    let baseline = ["HOME", "TMPDIR", "LANG"];
    let mut command = Command::new("/bin/sh");
    command
        .arg(probe("caller.sh"))
        .arg("record")
        .arg(&desk.cli)
        .args(["run", "--", "/usr/bin/awk", "-f"])
        .arg(probe("environment_keys.awk"))
        .args(["record/child-keys", CHILD_PATH])
        .current_dir(&project)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    desk.caller(&mut command, &baseline);
    let child = command.spawn().expect("start the caller");
    wait_for("access-allow", desk.cx);
    assert!(
        !project.join("record/child-keys").exists(),
        "nothing ran before approval"
    );
    click("access-allow", desk.cx);
    let ended = finish(child, desk.cx);
    // 31: the child's search path is the documented one, not the caller's.
    assert_eq!(ended.code, Some(31), "{}", ended.stderr);
    ended.assert_no_value();

    let keys = lines(&project.join("record/child-keys"));
    let expected: BTreeSet<String> = ["PATH"]
        .iter()
        .chain(&baseline)
        .chain(&TEMPLATE_KEYS)
        .map(|key| (*key).to_owned())
        .collect();
    assert_eq!(
        keys, expected,
        "the baseline present in the caller plus the template keys"
    );
    for key in CALLER_ONLY {
        assert!(!keys.contains(key), "{key} reached the child");
    }
    for key in BASELINE {
        assert_eq!(keys.contains(key), baseline.contains(&key), "{key}");
    }
    desk.assert_caller_unchanged(&project, &baseline);
    // The test process is the caller's parent. Its environment was never the child's.
    for key in TEMPLATE_KEYS {
        assert!(std::env::var_os(key).is_none());
    }
    desk.end();
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-5]
// @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
#[gpui::test]
fn a_child_on_a_terminal_reads_a_line_receives_ctrl_c_and_returns_its_status(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    desk.pair();
    let project = desk.project();
    let (user, token) = desk.digests();
    let literal = data_encoding::HEXLOWER.encode(&Sha256::digest(LITERAL));
    let baseline = ["HOME", "TERM", "LANG", "LC_CTYPE"];
    // macOS script(1) creates the terminal and copies what it shows to its own stdout.
    // Its stdin stays open: bytes written there are typed on the terminal.
    let mut command = Command::new("/usr/bin/script");
    command
        .args(["-q", "/dev/null", "/bin/sh"])
        .arg(probe("caller.sh"))
        .arg("record")
        .arg(&desk.cli)
        .args(["run", "--", "/usr/bin/python3"])
        .arg(probe("terminal_child.py"))
        .arg("record")
        .args([
            format!("API_USER:{user}"),
            format!("API_TOKEN:{token}"),
            format!("PLAIN:{literal}"),
        ])
        .args(["OV_TEST_UNRELATED_TOKEN:-", "NODE_OPTIONS:-", "PYTHONSTARTUP:-"])
        .args(["OXIDEVAULT_ACCESS_DIR:-", "TMPDIR:-", "LC_ALL:-"])
        .current_dir(&project)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    desk.caller(&mut command, &baseline);
    let mut child = command.spawn().expect("start the terminal");
    let mut keyboard = child.stdin.take().expect("terminal input");
    let record = project.join("record");
    wait_for("access-allow", desk.cx);
    assert!(!record.join("ready").exists(), "nothing ran before approval");
    click("access-allow", desk.cx);

    // `ready`: the child saw a terminal and every expected value, by digest.
    until("the child to start", desk.cx, || {
        record.join("ready").exists() || child.try_wait().expect("poll the terminal").is_some()
    });
    assert!(record.join("ready").exists(), "the child verified its environment");
    keyboard.write_all(b"terminal-line\n").expect("type a line");
    keyboard.flush().expect("type a line");
    until("the child to read the line", desk.cx, || {
        record.join("line").exists() || child.try_wait().expect("poll the terminal").is_some()
    });
    assert!(record.join("line").exists(), "the child read the typed line");
    assert!(!record.join("interrupted").exists());
    // Ctrl-C, typed on the terminal: its foreground process group receives SIGINT.
    keyboard.write_all(&[0x03]).expect("type Ctrl-C");
    keyboard.flush().expect("type Ctrl-C");
    let ended = finish(child, desk.cx);
    drop(keyboard);
    assert_eq!(
        ended.code,
        Some(42),
        "the child's own status after Ctrl-C: {}",
        ended.stdout
    );
    assert!(record.join("interrupted").exists(), "the child handled Ctrl-C itself");
    assert!(
        ended.stdout.contains("line-received"),
        "the child wrote to the terminal"
    );
    ended.assert_no_value();
    desk.assert_caller_unchanged(&project, &baseline);
    desk.end();
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// The real client, the real screen and a timed approval: the same command runs again
/// with no card, and one changed argument asks again.
#[gpui::test]
fn a_timed_approval_covers_the_same_command_and_a_changed_argument_asks_again(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    desk.pair();
    let project = desk.project();
    let run = |desk: &Desk<'_>, argument: &str| {
        let mut command = Command::new(&desk.cli);
        command
            .args(["run", "--", "/bin/echo", "synthetic-fixed", argument])
            .current_dir(&project)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        desk.caller(&mut command, &["HOME"]);
        command.spawn().expect("start the real terminal client")
    };
    let grants = |desk: &mut Desk<'_>| desk.app.update(desk.cx, |app, _| app.access_grants());

    // The first run asks. The person allows it for 15 minutes.
    let first = run(&desk, "synthetic-argument-71");
    wait_for("access-allow", desk.cx);
    desk.cx.background_executor.advance_clock(Duration::from_millis(700));
    desk.app
        .update(desk.cx, |app, cx| app.access_approve_for(900, false, cx))
        .expect("allow for a time");
    let ended = finish(first, desk.cx);
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(ended.stdout, "synthetic-fixed synthetic-argument-71\n");
    ended.assert_no_value();
    assert_eq!(grants(&mut desk), [(1, 1, 100, false)]);

    // The same command again: no card is ever waiting, and the answer is `granted`.
    let mut second = run(&desk, "synthetic-argument-71");
    let mut done = false;
    until("the covered run to end", desk.cx, || {
        done = second.try_wait().expect("poll the caller").is_some();
        done
    });
    assert_eq!(desk.app.read_with(desk.cx, OxideVault::access_pending_approvals), 0);
    let ended = finish(second, desk.cx);
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(ended.stdout, "synthetic-fixed synthetic-argument-71\n");
    assert!(
        ended.stderr.contains("Covered by a grant until") && ended.stderr.contains("(use 2 of 100)"),
        "the client reports the granted release"
    );
    ended.assert_no_value();
    assert_eq!(grants(&mut desk), [(1, 2, 100, false)]);

    // One changed argument is another plan: it asks, and a denial starts nothing.
    let third = run(&desk, "synthetic-argument-72");
    wait_for("access-allow", desk.cx);
    assert_eq!(desk.app.read_with(desk.cx, OxideVault::access_pending_approvals), 1);
    click("access-deny", desk.cx);
    let ended = finish(third, desk.cx);
    assert_ne!(ended.code, Some(0));
    assert!(ended.stdout.is_empty(), "the denied command did not run");
    assert_eq!(grants(&mut desk), [(1, 2, 100, false)]);

    // History names the grant for both uses and holds no argument.
    let journal = fs::read_to_string(desk.profile.join("policy.log")).expect("local access journal");
    let state = journal.lines().last().expect("a committed state");
    assert_eq!(state.matches("\"kind\":\"grant_used\"").count(), 2);
    assert_eq!(state.matches("\"kind\":\"grant_created\"").count(), 1);
    assert!(!journal.contains("synthetic-argument") && !journal.contains("synthetic-fixed"));
    desk.end();
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-7]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
/// Watch a real request from a second connection of the same enrollment.
/// The terminal transcript stays in memory and is never included in a failure.
#[gpui::test]
fn watch_tracks_a_request_and_the_desktop_decision(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    desk.pair();
    let project = desk.project();
    let mut monitor = Command::new("/usr/bin/script")
        .args([
            "-q",
            "/dev/null",
            "/bin/sh",
            "-c",
            r#"stty rows 24 cols 120; exec "$0" watch"#,
        ])
        .arg(&desk.cli)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("TERM", "xterm")
        .env("OXIDEVAULT_ACCESS_DIR", &desk.profile)
        .current_dir(&project)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = monitor.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = thread::spawn(move || {
        let mut buf = [0; 4096];
        while let Ok(size) = output.read(&mut buf) {
            if size == 0 || tx.send(buf[..size].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut screen = Vec::new();
    let mut seen = |word: &str| {
        screen.extend(rx.try_iter().flatten());
        let text = String::from_utf8_lossy(&screen);
        for value in VALUES.iter().chain(&[LITERAL, ENTRY, UNRELATED]) {
            assert!(!text.contains(value), "unexpected private text in watch");
        }
        text.contains(word)
    };
    until("the initial view", desk.cx, || seen("pending"));
    let child = Command::new(&desk.cli)
        .args(["run", "--", "/bin/echo", "example"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("OXIDEVAULT_ACCESS_DIR", &desk.profile)
        .current_dir(&project)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_for("access-allow", desk.cx);
    let started = std::time::Instant::now();
    until("the pending launch", desk.cx, || seen("echo"));
    assert!(started.elapsed() < Duration::from_secs(2));
    desk.cx.background_executor.advance_clock(Duration::from_millis(700));
    desk.app
        .update(desk.cx, |app, cx| app.access_approve_for(900, false, cx))
        .expect("desktop timed approval");
    let result = finish(child, desk.cx);
    result.assert_no_value();
    assert_eq!(result.code, Some(0));
    until("the remaining uses", desk.cx, || seen("uses"));
    monitor.stdin.as_mut().unwrap().write_all(b"q").unwrap();
    let ended = finish(monitor, desk.cx);
    reader.join().unwrap();
    assert!(seen("\x1b[?1049l"));
    ended.assert_no_value();
    desk.end();
}
