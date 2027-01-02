//! Exercise attended approval and cancellation through the desktop controls and a real local socket.
//!
//! @see docs/specs/300-local-access/spec.md [FR-2]
//! @see docs/specs/300-local-access/design.md [DES-PAIR]
//! @see docs/specs/320-approvals/spec.md [FR-4]
//! @see docs/specs/320-approvals/design.md [DES-LOCK]
#![cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]

use sha2::{Digest as _, Sha256};
use std::fs;
use std::io::{self, BufRead as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Barrier, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{TestAppContext, VisualTestContext};
use oxidevault_access::protocol::{self, Bearer, Code, Operation, Outcome, Request, ResultBody, Role};
use oxidevault_access::transport;
use oxidevault_app::app::OxideVault;
use oxidevault_app::{actions, prefs};

#[path = "support/access_flow.rs"]
mod access_flow;
#[path = "support/access_ui.rs"]
mod access_ui;
#[path = "support/cli.rs"]
mod cli;
use access_flow::{add_project, bind, shown};
use access_ui::{click, draw, open, wait_for};
use cli::cli_binary;

static PREFS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn exchange(stream: &mut UnixStream, id: &str, op: Operation) -> io::Result<Outcome> {
    protocol::write_request(stream, &Request::new(id, op)?)?;
    let reply = protocol::read_reply(stream)?;
    assert_eq!(reply.id(), id);
    Ok(reply.into_outcome())
}

fn confirm(runtime: PathBuf) -> thread::JoinHandle<io::Result<Outcome>> {
    thread::spawn(move || {
        let mut peer = transport::connect(&runtime)?;
        peer.set_read_timeout(Some(Duration::from_secs(10)))?;
        let Outcome::Success(ResultBody::PairCode { code }) = exchange(
            &mut peer,
            "begin",
            Operation::PairBegin {
                pairing_use: None,
                role: Role::Terminal,
                label: None,
            },
        )?
        else {
            return Err(io::Error::other("comparison code unavailable"));
        };
        exchange(&mut peer, "confirm", Operation::PairConfirm { code })
    })
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
#[gpui::test]
fn pairing_requires_a_desktop_decision_and_lock_removes_the_endpoint(cx: &mut TestAppContext) {
    let _guard = PREFS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::Builder::new()
        .prefix("ov-ui-")
        .tempdir_in("/private/tmp")
        .expect("short private temporary directory");
    let profile = temp.path().join("profile");
    let ipc = profile.join("ipc");
    let path = temp.path().join("vault.kdbx");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
    fs::copy(&source, &path).expect("synthetic KDBX");
    prefs::set_file_override(temp.path().join("prefs.conf"));
    let project = temp.path().join("sample-project");
    fs::create_dir(&project).expect("project directory");
    fs::write(
        project.join(".env.oxidevault"),
        "SAMPLE={{sample}}\nPLAIN=synthetic-literal\n",
    )
    .expect("synthetic template");
    let (app, cx) = open(path.clone(), profile.clone(), cx);
    let session = app.read_with(cx, |app, _| app.session()).expect("session");
    let (selected, title) = session.read_with(cx, |s, _| (s.results[0].id, s.results[0].title.clone()));
    session.update(cx, |s, cx| s.select(Some(selected), cx));
    let expected = session.read_with(cx, |s, _| {
        data_encoding::HEXLOWER.encode(&Sha256::digest(
            s.detail.as_ref().expect("selected fixture entry").password.as_bytes(),
        ))
    });
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(1100.)));
    cx.dispatch_action(actions::LocalAccess);
    click("access-enable", cx);
    // Bind from the project: add the folder, pick the alias, then an entry and a field.
    add_project(&project, None, cx);
    assert!(shown("alias-state-sample-not-bound", cx));
    bind("sample", &title, "Password", cx);
    assert!(shown("alias-state-sample-ready", cx));
    click("access-pair-terminal", cx);
    let denied = confirm(ipc.clone());
    wait_for("access-deny", cx);
    click("access-deny", cx);
    assert!(matches!(
        denied.join().expect("peer exited").expect("reply"),
        Outcome::Failure(Code::Denied)
    ));
    click("access-pair-label", cx);
    cx.simulate_input("Synthetic build terminal");
    click("access-pair-terminal", cx);
    let cli = cli_binary(temp.path());
    let mut pairing = cli::pairing_cli(&cli, &profile)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start real CLI pairing");
    let output = pairing.stdout.take().expect("pairing stdout");
    let on_terminal = thread::spawn(move || {
        let mut input = io::BufReader::new(output);
        let mut line = String::new();
        input.read_line(&mut line).expect("read terminal comparison code");
        let code = line
            .trim()
            .strip_prefix("Pairing code: ")
            .expect("CLI comparison prompt")
            .to_string();
        (input, code)
    });
    wait_for("pairing-code", cx);
    let (_output, code) = on_terminal.join().expect("terminal read");
    assert!(app.read_with(cx, |app, cx| app.displayed_pairing_code_matches(&code, cx)));
    writeln!(pairing.stdin.as_mut().expect("pairing stdin"), "{code}").expect("enter matching code");
    wait_for("access-allow", cx);
    click("access-allow", cx);
    assert_eq!(finish_cli(&mut pairing, cx), Some(0));
    let journal = fs::read_to_string(profile.join("policy.log")).expect("synthetic client policy");
    let policy: serde_json::Value =
        serde_json::from_str(journal.lines().last().expect("pair record")).expect("valid local policy");
    assert_eq!(policy["pairs"][0]["label"], "Synthetic build terminal");
    let bearer = oxidevault_access::credential::load(&profile).expect("CLI persisted authorized terminal pair");
    let query_project = project.clone();
    let runtime = ipc.clone();
    let query = thread::spawn(move || -> io::Result<Outcome> {
        let mut stream = transport::connect(&runtime)?;
        stream.set_read_timeout(Some(Duration::from_secs(8)))?;
        let authenticated = exchange(
            &mut stream,
            "authenticate",
            Operation::Authenticate {
                role: Role::Terminal,
                bearer,
                build: "synthetic-build".into(),
            },
        )?;
        assert!(matches!(authenticated, Outcome::Success(ResultBody::Session { .. })));
        exchange(
            &mut stream,
            "check",
            Operation::CheckBindings {
                project: query_project.to_str().expect("test path").into(),
                environment: None,
            },
        )
    });
    for _ in 0..150 {
        if query.is_finished() {
            break;
        }
        cx.background_executor.advance_clock(Duration::from_millis(100));
        draw(cx);
        thread::sleep(Duration::from_millis(10));
    }
    let Outcome::Success(ResultBody::Bindings { bindings }) = query.join().expect("client exited").expect("reply")
    else {
        panic!("no readiness results");
    };
    assert_eq!(bindings.get("sample"), Some(&protocol::BindingState::Ready));
    let script = project.join("probe.py");
    let script_source = format!(
        "import hashlib, os, pathlib, sys\n\
         pathlib.Path('started').touch()\n\
         assert hashlib.sha256(os.environ['SAMPLE'].encode()).hexdigest() == '{expected}'\n\
         assert 'CALLER' not in os.environ\n\
         sys.exit(29)\n"
    );
    // The child gets a minimal environment: the terminal's own `CALLER` does not reach it.
    fs::write(&script, script_source).expect("write test child");
    let mut allowed = start_cli(&cli, &profile, &project, &script);
    wait_for("access-allow", cx);
    // The card leads with what runs, then where, then what is released. Literal keys are
    // only counted.
    let card = [
        "approval-program",
        "approval-arguments",
        "approval-project",
        "approval-environment",
        "approval-value-0",
        "approval-literals",
        "approval-remaining",
        "access-allow",
    ]
    .map(|part| cx.debug_bounds(part).unwrap_or_else(|| panic!("missing {part}")).top());
    assert!(card.is_sorted(), "approval card order");
    assert!(cx.debug_bounds("approval-value-1").is_none());
    click("access-allow", cx);
    assert_eq!(finish_cli(&mut allowed, cx), Some(29));
    // Compile a native recipient with the same toolchain as the test. Only the fingerprint
    // crosses the harness boundary. The field itself arrives through the approved launch.
    let fingerprint = session.read_with(cx, |s, _| {
        use std::hash::{DefaultHasher, Hash as _, Hasher as _};
        let mut hash = DefaultHasher::new();
        s.detail
            .as_ref()
            .expect("selected fixture entry")
            .password
            .as_str()
            .hash(&mut hash);
        hash.finish().to_string()
    });
    let probe = temp.path().join("rust-probe");
    let source_probe = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/launch_probe.rs");
    assert!(
        Command::new("rustc")
            .arg("--edition=2024")
            .arg(source_probe)
            .arg("-o")
            .arg(&probe)
            .status()
            .expect("compile synthetic Rust recipient")
            .success()
    );
    // The child receives no variable of the terminal beyond the minimal set, so the
    // fingerprint travels as an argument.
    let mut native = terminal(&cli, &profile, &project)
        .env("SAMPLE", "should-be-overridden")
        .args(["run", "--"])
        .arg(probe)
        .arg(&fingerprint)
        .args(["two words", "literal=argument"])
        .spawn()
        .expect("request native child");
    wait_for("access-allow", cx);
    click("access-allow", cx);
    assert_eq!(finish_cli(&mut native, cx), Some(17));
    assert_eq!(fs::read(project.join("rust-started")).expect("Rust sentinel"), b"ok");
    let sentinel = project.join("started");
    assert!(sentinel.exists());
    fs::remove_file(&sentinel).expect("reset sentinel");
    let mut denied = terminal(&cli, &profile, &project)
        .args(["run", "--", "/usr/bin/python3"])
        .arg(&script)
        .arg("long synthetic argument ".repeat(48))
        .spawn()
        .expect("request long command");
    wait_for("access-deny", cx);
    for (width, height) in [(800., 600.), (960., 720.), (800., 600.)] {
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
        draw(cx);
        draw(cx);
        assert_eq!(app.read_with(cx, OxideVault::access_pending_approvals), 1);
        let screen = cx.debug_bounds("local-access-panel").expect("panel");
        for selector in ["access-deny", "access-allow-for", "access-allow"] {
            let button = cx.debug_bounds(selector).expect("decision");
            assert!(
                screen.contains(&button.origin) && screen.contains(&button.bottom_right()),
                "{selector}: {button:?} in {screen:?}"
            );
        }
    }
    click("access-deny", cx);
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(1100.)));
    assert_ne!(finish_cli(&mut denied, cx), Some(0));
    assert!(!sentinel.exists());
    let mut changed = start_cli(&cli, &profile, &project, &script);
    wait_for("access-allow", cx);
    fs::write(project.join(".env.oxidevault"), "SAMPLE={{sample}}\nCHANGED=yes\n").expect("change pending plan");
    click("access-allow", cx);
    assert_ne!(finish_cli(&mut changed, cx), Some(0));
    assert!(!sentinel.exists());
    let other_project = temp.path().join("other-project");
    fs::create_dir(&other_project).expect("second synthetic project");
    fs::write(other_project.join(".env.oxidevault"), "SAMPLE={{sample}}\n").expect("same project alias");
    assert_eq!(check_status(&cli, &profile, &other_project, cx), Some(3));
    assert_eq!(check_status(&cli, &profile, &project, cx), Some(0));
    let tool = project.join("sample-touch");
    fs::copy("/usr/bin/touch", &tool).expect("synthetic executable copy");
    let mut relocated = terminal(&cli, &profile, &project)
        .args(["run", "--"])
        .arg(&tool)
        .arg(&sentinel)
        .spawn()
        .expect("invoke local executable");
    wait_for("access-allow", cx);
    let replacement = project.join("other-touch");
    fs::copy("/usr/bin/touch", &replacement).expect("new executable inode");
    fs::rename(&replacement, &tool).expect("replace pending executable");
    click("access-allow", cx);
    assert_ne!(finish_cli(&mut relocated, cx), Some(0));
    assert!(!sentinel.exists());

    let private_arg = "synthetic-private-argument";
    let mut interrupted = terminal(&cli, &profile, &project)
        .args(["run", "--", "/usr/bin/python3"])
        .arg(&script)
        .arg(private_arg)
        .stdout(Stdio::piped())
        .spawn()
        .expect("request with a disposable argument");
    wait_for("access-allow", cx);
    let journal_path = profile.join("policy.log");
    let held = profile.join("held.log");
    fs::rename(&journal_path, &held).expect("make journal unavailable before approval");
    click("access-allow", cx);
    assert_eq!(finish_cli(&mut interrupted, cx), Some(3));
    let output = interrupted.wait_with_output().expect("read bounded failure output");
    assert!(output.stdout.is_empty());
    // The CLI prints its waiting line only when the answer takes a moment, and then first. A next
    // step follows the unchanged failure line.
    let stderr = String::from_utf8(output.stderr).expect("CLI guidance is UTF-8");
    let stderr = stderr
        .strip_prefix("Waiting for approval in OxideVault (60 s)…\n")
        .unwrap_or(&stderr);
    assert!(
        stderr.starts_with("oxidevault-cli: OxideVault is not accepting requests\n"),
        "unexpected failure text"
    );
    assert!(stderr.contains("Next:"));
    assert!(!sentinel.exists());
    let journal = fs::read_to_string(&held).expect("read local test journal");
    assert!(!journal.contains(private_arg));
    let before: serde_json::Value =
        serde_json::from_str(journal.lines().last().expect("saved state")).expect("valid local state");
    let last_event = before["events"].as_array().expect("recorded decisions").last().unwrap();
    assert_eq!(last_event["outcome"], "intent");
    let id = &last_event["id"];
    fs::rename(held, &journal_path).expect("restore the original journal");
    click("access-disable", cx);
    assert!(transport::connect(&ipc).is_err());
    click("access-enable", cx);
    let journal = fs::read_to_string(&journal_path).expect("read recovered local journal");
    let after: serde_json::Value =
        serde_json::from_str(journal.lines().last().expect("recovery record")).expect("valid recovered state");
    assert!(
        after["events"]
            .as_array()
            .expect("decisions")
            .iter()
            .any(|event| { event["id"] == *id && event["outcome"] == "unknown" && event["receipt"].is_null() })
    );
    assert!(!sentinel.exists());
    let mut locking = start_cli(&cli, &profile, &project, &script);
    wait_for("access-allow", cx);
    cx.dispatch_action(actions::Lock);
    draw(cx);
    assert!(app.read_with(cx, |app, _| app.session().is_none()));
    assert!(transport::connect(&ipc).is_err());
    assert_ne!(finish_cli(&mut locking, cx), Some(0));
    assert!(!sentinel.exists());
    assert_eq!(
        fs::read(&path).expect("vault after read-only operations"),
        fs::read(&source).expect("fixture")
    );
    cx.simulate_input("ov-fixture-password");
    cx.simulate_keystrokes("enter");
    draw(cx);
    cx.dispatch_action(actions::LocalAccess);
    click("access-enable", cx);
    let reopened = app.read_with(cx, |app, _| app.session()).expect("reopened session");
    let field_marker = "synthetic-oversize-field";
    reopened.update(cx, |s, cx| {
        s.select(Some(selected), cx);
        let mut edit = oxidevault_core::EntryEdit::from(s.detail.as_ref().expect("bound entry"));
        edit.password = format!("{field_marker}{}", "x".repeat(protocol::MAX_FRAME)).into();
        s.execute(oxidevault_core::Command::UpdateEntry { id: selected, edit }, cx)
            .expect("save an oversized protected field");
    });
    let mut saving = start_cli(&cli, &profile, &project, &script);
    wait_for("access-allow", cx);
    reopened.update(cx, oxidevault_app::session::Session::save);
    wait_for("access-resume", cx);
    assert_ne!(finish_cli(&mut saving, cx), Some(0));
    assert!(!sentinel.exists());
    assert!(!reopened.read_with(cx, |s, _| s.is_dirty()));
    click("access-resume", cx);
    let mut oversized = terminal(&cli, &profile, &project)
        .args(["run", "--", "/usr/bin/python3"])
        .arg(&script)
        .stdout(Stdio::piped())
        .spawn()
        .expect("request an over-limit field");
    wait_for("access-allow", cx);
    click("access-allow", cx);
    assert_eq!(finish_cli(&mut oversized, cx), Some(5));
    let output = oversized.wait_with_output().expect("bounded error");
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).expect("CLI guidance is UTF-8");
    assert_eq!(
        stderr
            .strip_prefix("Waiting for approval in OxideVault (60 s)…\n")
            .unwrap_or(&stderr),
        "oxidevault-cli: result exceeds the local message limit\n"
    );
    assert!(
        !fs::read_to_string(&journal_path)
            .expect("audit journal")
            .contains(field_marker)
    );
    assert!(!sentinel.exists());
    let mut switching = start_cli(&cli, &profile, &project, &script);
    wait_for("access-allow", cx);
    let other_vault = temp.path().join("other.kdbx");
    fs::copy(&source, &other_vault).expect("second synthetic vault");
    cx.dispatch_action(actions::OpenVault);
    draw(cx);
    cx.simulate_path_prompt_response(|_| Some(vec![other_vault.clone()]));
    draw(cx);
    assert!(app.read_with(cx, |app, _| app.session().is_none()));
    assert_ne!(finish_cli(&mut switching, cx), Some(0));
    assert!(!sentinel.exists());
    cx.simulate_input("ov-fixture-password");
    cx.simulate_keystrokes("enter");
    draw(cx);
    cx.dispatch_action(actions::LocalAccess);
    click("access-enable", cx);
    assert_eq!(check_status(&cli, &profile, &project, cx), Some(3));
    click("access-disable", cx);
    assert_eq!(
        fs::read(other_vault).expect("second vault"),
        fs::read(source).expect("fixture")
    );
}

fn terminal(cli: &Path, profile: &Path, project: &Path) -> Command {
    let mut command = Command::new(cli);
    command
        .current_dir(project)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("OXIDEVAULT_ACCESS_DIR", profile)
        .env("CALLER", "synthetic")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

fn start_cli(cli: &Path, profile: &Path, project: &Path, script: &Path) -> Child {
    terminal(cli, profile, project)
        .args(["run", "--", "/usr/bin/python3"])
        .arg(script)
        .spawn()
        .expect("start CLI")
}

fn check_status(cli: &Path, profile: &Path, project: &Path, cx: &mut VisualTestContext) -> Option<i32> {
    let mut child = terminal(cli, profile, project)
        .arg("check")
        .spawn()
        .expect("start real CLI readiness check");
    finish_cli(&mut child, cx)
}

fn finish_cli(child: &mut Child, cx: &mut VisualTestContext) -> Option<i32> {
    for _ in 0..180 {
        cx.background_executor.advance_clock(Duration::from_millis(100));
        draw(cx);
        if let Some(status) = child.try_wait().expect("poll CLI") {
            return status.code();
        }
        thread::sleep(Duration::from_millis(10));
    }
    child.kill().expect("kill timed-out CLI");
    child.wait().expect("reap CLI");
    panic!("CLI did not complete");
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
#[gpui::test]
fn idle_suspends_external_access_while_unsaved_work_survives(cx: &mut TestAppContext) {
    let _guard = PREFS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::Builder::new()
        .prefix("ov-idle-")
        .tempdir_in("/private/tmp")
        .expect("short private directory");
    let path = temp.path().join("vault.kdbx");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
    fs::copy(&source, &path).expect("copy synthetic vault");
    let prefs_file = temp.path().join("prefs.conf");
    fs::write(&prefs_file, "idle_minutes=1\n").expect("isolated idle settings");
    prefs::set_file_override(prefs_file);
    let (app, cx) = open(path.clone(), temp.path().join("profile"), cx);
    let session = app.read_with(cx, |app, _| app.session()).expect("session");
    session.update(cx, |s, cx| {
        let parent = s.tree.as_ref().expect("group tree").id;
        s.execute(
            oxidevault_core::Command::CreateGroup {
                parent,
                name: "Unsaved sample".into(),
            },
            cx,
        )
        .expect("unsaved edit");
    });
    cx.dispatch_action(actions::LocalAccess);
    click("access-enable", cx);
    cx.background_executor.advance_clock(Duration::from_secs(60));
    draw(cx);
    // The cover hides this screen with the vault. The master password brings it back, and
    // local access stays suspended until it is resumed there.
    assert!(cx.debug_bounds("cover").is_some());
    assert!(cx.debug_bounds("access-resume").is_none());
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    cx.simulate_input("ov-fixture-password");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(cx.debug_bounds("cover").is_none());
    assert!(cx.debug_bounds("access-resume").is_some());
    assert!(app.read_with(cx, |app, _| app.session().is_some()));
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    assert_eq!(
        fs::read(path).expect("original file"),
        fs::read(source).expect("fixture")
    );
    click("access-resume", cx);
    assert!(cx.debug_bounds("access-resume").is_none());
    assert!(cx.debug_bounds("access-pair-terminal").is_some());
    click("access-disable", cx);
}

/// One client connection served from its own thread, so a request can wait for a decision
/// while the test drives the desktop.
struct Peer {
    requests: mpsc::Sender<(Operation, Option<Arc<Barrier>>)>,
    replies: mpsc::Receiver<io::Result<Outcome>>,
    socket: UnixStream,
}

impl Peer {
    fn open(ipc: &Path) -> Self {
        let mut stream = transport::connect(ipc).expect("connect real local transport");
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .expect("bound worker I/O");
        let socket = stream.try_clone().expect("second handle");
        let (requests, rx) = mpsc::channel::<(Operation, Option<Arc<Barrier>>)>();
        let (reply, replies) = mpsc::channel();
        thread::spawn(move || {
            for (seq, (operation, start)) in rx.into_iter().enumerate() {
                if let Some(start) = start {
                    start.wait();
                }
                let outcome = exchange(&mut stream, &format!("r{seq}"), operation);
                let ended = outcome.is_err();
                if reply.send(outcome).is_err() || ended {
                    break;
                }
            }
        });
        Self {
            requests,
            replies,
            socket,
        }
    }

    /// Close the connection now, as a client that exits while its request waits.
    fn close(self) {
        self.socket
            .shutdown(std::net::Shutdown::Both)
            .expect("close the connection");
    }

    /// A new connection authenticated as an existing terminal pair.
    fn terminal(ipc: &Path, bearer: &Bearer, cx: &mut VisualTestContext) -> Self {
        let peer = Self::open(ipc);
        let bearer = Bearer::new(bearer.expose().to_owned()).expect("synthetic enrollment");
        let role = Role::Terminal;
        assert!(matches!(
            peer.exchange(
                Operation::Authenticate {
                    role,
                    bearer,
                    build: "synthetic-build".into(),
                },
                cx
            ),
            Outcome::Success(ResultBody::Session { .. })
        ));
        peer
    }

    fn send(&self, operation: Operation) {
        self.requests
            .send((operation, None))
            .expect("worker receives operation");
    }

    /// Hold the request until every party of `start` is ready to write.
    fn send_at(&self, operation: Operation, start: &Arc<Barrier>) {
        self.requests
            .send((operation, Some(start.clone())))
            .expect("worker receives operation");
    }

    /// The reply, when one has arrived.
    fn poll(&self) -> Option<Outcome> {
        match self.replies.try_recv() {
            Ok(result) => Some(result.expect("desktop reply")),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => panic!("worker exited before replying"),
        }
    }

    fn next(&self, cx: &mut VisualTestContext) -> Outcome {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(outcome) = self.poll() {
                return outcome;
            }
            assert!(Instant::now() < end, "desktop request deadline");
            pump(cx);
        }
    }

    fn exchange(&self, operation: Operation, cx: &mut VisualTestContext) -> Outcome {
        self.send(operation);
        self.next(cx)
    }
}

/// Let the desktop run one watch tick and redraw.
fn pump(cx: &mut VisualTestContext) {
    cx.background_executor.advance_clock(Duration::from_millis(100));
    draw(cx);
    thread::sleep(Duration::from_millis(5));
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..10 {
        pump(cx);
    }
}

/// Pair one terminal through the desktop controls and return its bearer.
fn pair_terminal(ipc: &Path, label: &str, cx: &mut VisualTestContext) -> Bearer {
    pair_terminal_for(ipc, label, None, cx)
}

fn pair_terminal_for(
    ipc: &Path,
    label: &str,
    pairing_use: Option<protocol::PairingUse>,
    cx: &mut VisualTestContext,
) -> Bearer {
    click("access-pair-label", cx);
    cx.simulate_input(label);
    click("access-pair-terminal", cx);
    let peer = Peer::open(ipc);
    let Outcome::Success(ResultBody::PairCode { code }) = peer.exchange(
        Operation::PairBegin {
            pairing_use,
            role: Role::Terminal,
            label: None,
        },
        cx,
    ) else {
        panic!("expected comparison code")
    };
    peer.send(Operation::PairConfirm { code });
    wait_for("access-allow", cx);
    click("access-allow", cx);
    let Outcome::Success(ResultBody::Paired { bearer }) = peer.next(cx) else {
        panic!("expected enrolled terminal")
    };
    bearer
}

/// Send the same request from two connections at one instant. Exactly one is answered, and
/// with `busy`. Returns the connection whose request waits, then the refused one.
fn race<'a>(
    first: &'a Peer,
    second: &'a Peer,
    operation: &dyn Fn() -> Operation,
    cx: &mut VisualTestContext,
) -> (&'a Peer, &'a Peer) {
    let start = Arc::new(Barrier::new(2));
    first.send_at(operation(), &start);
    second.send_at(operation(), &start);
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        for (peer, other) in [(first, second), (second, first)] {
            if let Some(outcome) = peer.poll() {
                assert!(
                    matches!(outcome, Outcome::Failure(Code::Busy)),
                    "the request that lost is answered busy"
                );
                settle(cx);
                assert!(other.poll().is_none(), "the request that won still waits");
                return (other, peer);
            }
        }
        assert!(Instant::now() < end, "neither request was answered");
        pump(cx);
    }
}

/// Outcome of every run the journal recorded, oldest first. One entry per intent.
fn recorded_runs(profile: &Path) -> Vec<String> {
    let journal = fs::read_to_string(profile.join("policy.log")).expect("journal");
    let state: serde_json::Value = serde_json::from_str(journal.lines().last().expect("state")).expect("valid state");
    state["events"]
        .as_array()
        .expect("events")
        .iter()
        .filter(|event| event["operation"] == "launch")
        .map(|event| event["outcome"].as_str().expect("outcome").to_owned())
        .collect()
}

#[gpui::test]
fn one_pair_holds_one_pending_approval_across_its_connections_over_the_real_socket(cx: &mut TestAppContext) {
    let _guard = PREFS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::Builder::new()
        .prefix("ov-slot-")
        .tempdir_in("/private/tmp")
        .expect("short private temporary directory");
    let profile = temp.path().join("profile");
    let ipc = profile.join("ipc");
    let path = temp.path().join("vault.kdbx");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
    fs::copy(&source, &path).expect("synthetic KDBX");
    prefs::set_file_override(temp.path().join("prefs.conf"));
    fs::create_dir(temp.path().join("sample-project")).expect("project directory");
    let project = temp
        .path()
        .join("sample-project")
        .canonicalize()
        .expect("canonical project");
    let template = project.join(".env.oxidevault");
    fs::write(&template, "SAMPLE={{sample}}\n").expect("synthetic template");
    let (app, cx) = open(path.clone(), profile.clone(), cx);
    // The test platform records notifications instead of posting them.
    cx.update(|_, cx| cx.set_app_identity("dev.oxidevault.test", "OxideVault"));
    let session = app.read_with(cx, |app, _| app.session()).expect("session");
    let title = session.read_with(cx, |s, _| s.results[0].title.clone());
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(1200.)));
    cx.dispatch_action(actions::LocalAccess);
    click("access-enable", cx);
    let pair_a = pair_terminal(&ipc, "Synthetic terminal A", cx);
    click("access-tab-clients", cx);
    let pair_b = pair_terminal(&ipc, "Synthetic terminal B", cx);
    click("access-tab-projects", cx);
    add_project(&project, None, cx);
    bind("sample", &title, "Password", cx);
    assert!(shown("alias-state-sample-ready", cx));

    // Saving a binding closes every connection, so the clients connect after it.
    let run = || Operation::Launch {
        masking: oxidevault_access::protocol::Masking::Off,
        project: project.to_str().expect("test path").into(),
        environment: None,
        executable: "/bin/echo".into(),
        argv: vec![],
    };
    let (a1, a2) = (Peer::terminal(&ipc, &pair_a, cx), Peer::terminal(&ipc, &pair_a, cx));
    let b = Peer::terminal(&ipc, &pair_b, cx);
    settle(cx);
    let announced = cx.shown_system_notifications().len();
    assert_eq!(announced, 2, "one notification for each pairing prompt");
    assert!(recorded_runs(&profile).is_empty());
    let counts = |cx: &mut VisualTestContext| {
        settle(cx);
        (
            app.read_with(cx, OxideVault::access_pending_approvals),
            recorded_runs(&profile).len(),
            cx.shown_system_notifications().len() - announced,
        )
    };

    // Pair A's two connections ask together while nothing waits: the winner is visible.
    let (winner, loser) = race(&a1, &a2, &run, cx);
    assert!(shown("access-pending", cx) && shown("access-deny", cx));
    assert_eq!(counts(cx), (1, 1, 1), "one card, one intent, one notification");
    // Asking again while the card is visible is refused the same way, with nothing new.
    assert!(matches!(loser.exchange(run(), cx), Outcome::Failure(Code::Busy)));
    assert_eq!(counts(cx), (1, 1, 1));
    assert_eq!(recorded_runs(&profile), ["intent"]);
    // A request that needs no decision is still answered on the refused connection.
    let check = Operation::CheckBindings {
        project: project.to_str().expect("test path").into(),
        environment: None,
    };
    assert!(matches!(
        loser.exchange(check, cx),
        Outcome::Success(ResultBody::Bindings { .. })
    ));
    // Another pair queues behind it and is announced once.
    b.send(run());
    assert_eq!(counts(cx), (2, 2, 2));
    assert!(b.poll().is_none() && winner.poll().is_none());
    // Denial frees pair A's slot. Pair B's card is now the visible one.
    click("access-deny", cx);
    assert!(matches!(winner.next(cx), Outcome::Failure(Code::Denied)));
    assert_eq!(counts(cx), (1, 2, 2));
    assert_eq!(recorded_runs(&profile), ["denied", "intent"]);

    // Pair A's connections ask together again. The winner now waits behind pair B's
    // visible card, and holds the slot before its own card is ever shown.
    let (winner, loser) = race(&a1, &a2, &run, cx);
    assert_eq!(counts(cx), (2, 3, 3), "one more card, intent and notification");
    assert!(matches!(loser.exchange(run(), cx), Outcome::Failure(Code::Busy)));
    assert_eq!(counts(cx), (2, 3, 3));
    assert!(b.poll().is_none() && winner.poll().is_none());
    click("access-deny", cx);
    assert!(matches!(b.next(cx), Outcome::Failure(Code::Denied)));
    // Pair A's card is visible now. Pair B queues again behind it, and pair A's other
    // connection is still refused.
    b.send(run());
    assert_eq!(counts(cx), (2, 4, 4));
    assert!(matches!(loser.exchange(run(), cx), Outcome::Failure(Code::Busy)));
    assert_eq!(counts(cx), (2, 4, 4));

    // Approval and release free the slot: the connection refused before is admitted.
    wait_for("access-allow", cx);
    click("access-allow", cx);
    assert!(matches!(winner.next(cx), Outcome::Success(ResultBody::Released { .. })));
    loser.send(run());
    assert_eq!(counts(cx), (2, 5, 5));
    assert!(
        loser.poll().is_none(),
        "the freed slot is claimed and the request waits"
    );
    assert!(matches!(winner.exchange(run(), cx), Outcome::Failure(Code::Busy)));
    // A client that goes away frees its slot too. Its late closing cannot take the slot
    // from the request that claims it next.
    let (gone, kept) = if std::ptr::eq(loser, &a1) { (a1, a2) } else { (a2, a1) };
    gone.close();
    assert_eq!(counts(cx), (1, 5, 5));
    kept.send(run());
    assert_eq!(counts(cx), (2, 6, 6));
    assert!(kept.poll().is_none());
    let third = Peer::terminal(&ipc, &pair_a, cx);
    assert!(matches!(third.exchange(run(), cx), Outcome::Failure(Code::Busy)));
    assert_eq!(counts(cx), (2, 6, 6));

    // Pair B's card is the visible one, then pair A's.
    click("access-deny", cx);
    assert!(matches!(b.next(cx), Outcome::Failure(Code::Denied)));
    wait_for("access-deny", cx);
    click("access-deny", cx);
    assert!(matches!(kept.next(cx), Outcome::Failure(Code::Denied)));
    assert_eq!(counts(cx), (0, 6, 6));
    assert!(!shown("access-pending", cx));
    let outcomes = recorded_runs(&profile);
    assert_eq!(outcomes.iter().filter(|outcome| *outcome == "denied").count(), 4);
    assert_eq!(outcomes.iter().filter(|outcome| *outcome == "cancelled").count(), 1);

    // A template that sets a reserved key is refused before any card is queued.
    for line in ["PATH=/synthetic/bin", "DYLD_INSERT_LIBRARIES=/synthetic/lib"] {
        fs::write(&template, format!("SAMPLE={{{{sample}}}}\n{line}\n")).expect("reserved key");
        assert!(
            matches!(kept.exchange(run(), cx), Outcome::Failure(Code::InvalidTemplate)),
            "{line}"
        );
        assert_eq!(counts(cx), (0, 6, 6), "{line}");
    }
    click("access-disable", cx);
    assert_eq!(
        fs::read(&path).expect("vault after read-only operations"),
        fs::read(&source).expect("fixture")
    );
}

// @see docs/specs/410-agent-tools/spec.md [FR-5]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]
#[gpui::test]
fn exact_scan_needs_one_decision_and_copies_only_the_current_report_until_dismissal_or_lock(cx: &mut TestAppContext) {
    let _guard = PREFS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::Builder::new()
        .prefix("ov-scan-")
        .tempdir_in("/private/tmp")
        .expect("isolated profile");
    let profile = temp.path().join("profile");
    let ipc = profile.join("ipc");
    let path = temp.path().join("vault.kdbx");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
    fs::copy(source, &path).expect("synthetic KDBX");
    prefs::set_file_override(temp.path().join("prefs.conf"));
    let project = temp.path().join("sample-project");
    fs::create_dir(&project).expect("project");
    fs::write(project.join(".env.oxidevault"), "SAMPLE={{scan_alias}}\n").expect("template");
    let marker = "synthetic/scan 12345";
    let file = "canary-file.txt";
    let input = format!("first\n{marker}\nsynthetic%2Fscan%2012345\n");
    fs::write(project.join(file), &input).expect("synthetic input");
    let (app, cx) = open(path, profile.clone(), cx);
    let session = app.read_with(cx, |app, _| app.session()).expect("session");
    let title = session.update(cx, |s, cx| {
        let id = s.results[0].id;
        s.select(Some(id), cx);
        let mut edit = oxidevault_core::EntryEdit::from(s.detail.as_ref().expect("fixture entry"));
        edit.password = marker.to_owned().into();
        let title = edit.title.clone();
        s.execute(oxidevault_core::Command::UpdateEntry { id, edit }, cx)
            .expect("set synthetic marker");
        s.save(cx);
        title
    });
    draw(cx);
    assert!(session.read_with(cx, |s, _| !s.is_busy() && !s.is_dirty()));
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(1600.)));
    cx.dispatch_action(actions::LocalAccess);
    click("access-enable", cx);
    let bearer = pair_terminal_for(&ipc, "Synthetic scan terminal", Some(protocol::PairingUse::Agent), cx);
    add_project(&project, None, cx);
    bind("scan_alias", &title, "Password", cx);
    let peer = Peer::terminal(&ipc, &bearer, cx);
    assert!(matches!(
        peer.exchange(
            Operation::DoctorProbe {
                project: None,
                environment: None
            },
            cx
        ),
        Outcome::Success(ResultBody::Probe {
            paired: true,
            pairing_use: Some(protocol::PairingUse::Agent),
            ..
        })
    ));
    let request = |cx: &mut VisualTestContext| {
        peer.send(Operation::ScanExact {
            project: project.to_str().expect("test path").into(),
            environment: None,
            paths: vec![file.into()],
        });
        wait_for("access-allow", cx);
        assert!(!shown("access-allow-for", cx));
        assert!(!shown("access-scan-report", cx));
        assert!(!shown("copy-scan-report", cx));
        assert_eq!(
            app.read_with(cx, |app, cx| app.access_text("access-allow-label", cx))
                .as_deref(),
            Some("Allow once")
        );
        let details = app.read_with(cx, |app, cx| app.access_texts("approval-detail-", cx));
        assert!(details.iter().any(|(_, line)| line.contains("Synthetic scan terminal")));
        assert!(details.iter().any(|(_, line)| line.contains("sample-project")));
        for expected in [
            "Environment: default (.env.oxidevault)",
            "Files: 1",
            "Read limit: 16 MiB",
            "Eligible values: 1",
            "Results stay on this desktop.",
        ] {
            assert!(details.iter().any(|(_, line)| line == expected), "missing {expected}");
        }
    };
    let approve = |cx: &mut VisualTestContext| {
        request(cx);
        click("access-allow", cx);
        assert!(matches!(
            peer.next(cx),
            Outcome::Success(ResultBody::Scanned { examined: 1, skipped, not_compared: false }) if skipped.is_empty()
        ));
        wait_for("access-scan-report", cx);
        app.read_with(cx, |app, cx| app.access_text("access-scan-report", cx))
            .expect("desktop report")
    };
    let clipboard = |cx: &mut VisualTestContext| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    };

    request(cx);
    click("access-deny", cx);
    assert!(matches!(peer.next(cx), Outcome::Failure(Code::Denied)));
    assert!(!shown("access-scan-report", cx) && clipboard(cx).is_empty());

    let report = approve(cx);
    for line in [2, 3] {
        assert!(report.lines().any(|row| row == format!("{file}:{line} — scan_alias")));
    }
    assert!(!report.contains(marker) && !report.contains("synthetic%2F") && !report.contains("first"));
    assert!(clipboard(cx).is_empty(), "display copies nothing");
    click("copy-scan-report", cx);
    assert!(clipboard(cx) == report, "only the report was copied");
    let (notice, failed) = app.read_with(cx, OxideVault::access_notice).expect("copy confirmation");
    assert!(!failed && !notice.contains(file) && !notice.contains("scan_alias") && !notice.contains(marker));
    cx.background_executor.advance_clock(Duration::from_secs(31));
    draw(cx);
    assert!(clipboard(cx).is_empty(), "timed clear");
    click("copy-scan-report", cx);
    assert!(clipboard(cx) == report);
    click("access-dismiss-scan", cx);
    assert!(!shown("access-scan-report", cx) && !shown("copy-scan-report", cx) && clipboard(cx).is_empty());

    // A later copy belongs to the user. Leaving the panel must forget the report
    // without clearing that replacement or restoring the report on the next visit.
    assert!(approve(cx) == report);
    click("copy-scan-report", cx);
    assert!(clipboard(cx) == report);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("replacement".into()));
    click("access-back", cx);
    assert!(clipboard(cx) == "replacement");
    cx.dispatch_action(actions::LocalAccess);
    assert!(!shown("access-scan-report", cx) && !shown("copy-scan-report", cx));

    // Exercise the installed command shape against this same desktop and disposable pairing.
    oxidevault_access::credential::save(&profile, &bearer).expect("fixture pairing");
    let cli = cli_binary(temp.path());
    let blank = "x".repeat(marker.len());
    for json in [false, true] {
        let mut baseline = None;
        for (a, b, hits) in [
            (&*blank, &*blank, 0),
            (marker, &*blank, 1),
            (&*blank, marker, 1),
            (marker, marker, 2),
        ] {
            fs::write(project.join(file), format!("{a}\n{b}\n")).unwrap();
            let mut command = terminal(&cli, &profile, &project);
            command.args(["scan", "--exact"]).stdout(Stdio::piped());
            if json {
                command.arg("--json");
            }
            let mut child = command.spawn().expect("exact scan");
            wait_for("access-allow", cx);
            click("access-allow", cx);
            let status = finish_cli(&mut child, cx);
            let out = child.wait_with_output().unwrap();
            assert_eq!(status, Some(0));
            assert!(!out.stdout.is_empty());
            let receipt = (status, out.stdout, out.stderr);
            assert!(baseline.get_or_insert_with(|| receipt.clone()) == &receipt);
            wait_for("access-scan-report", cx);
            let result = app
                .read_with(cx, |app, cx| app.access_text("access-scan-report", cx))
                .unwrap();
            assert_eq!(result.matches("scan_alias").count(), hits);
            for stream in [&receipt.1, &receipt.2] {
                let text = String::from_utf8_lossy(stream);
                assert!(!text.contains("scan_alias") && !text.contains(file) && !text.contains(marker));
            }
            click("access-dismiss-scan", cx);
        }
    }
    oxidevault_access::credential::remove(&profile).expect("remove fixture pairing");

    fs::write(project.join(file), "x".repeat(input.len())).expect("clean input");
    let clean = approve(cx);
    assert!(clean.contains("No matches in examined files.") && !clean.contains(file) && !clean.contains("scan_alias"));
    click("copy-scan-report", cx);
    assert!(!clean.is_empty() && clipboard(cx) == clean);
    cx.dispatch_action(actions::Lock);
    draw(cx);
    assert!(app.read_with(cx, |app, _| app.session().is_none()));
    assert!(!shown("access-scan-report", cx) && clipboard(cx).is_empty());
}
