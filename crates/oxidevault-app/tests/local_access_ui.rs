//! Exercise attended approval and cancellation through the desktop controls and a real local socket.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-3] [FR-7] [DES-SESSION]
#![cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]

use sha2::{Digest as _, Sha256};
use std::fs;
use std::io::{self, BufRead as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use gpui::{TestAppContext, VisualTestContext};
use oxidevault_access::protocol::{self, Code, Operation, Outcome, Request, ResultBody, Role};
use oxidevault_access::transport;
use oxidevault_app::{actions, prefs};

#[path = "support/access_ui.rs"]
mod access_ui;
#[path = "support/cli.rs"]
mod cli;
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
        let Outcome::Success(ResultBody::PairCode { code }) =
            exchange(&mut peer, "begin", Operation::PairBegin { role: Role::Terminal })?
        else {
            return Err(io::Error::other("comparison code unavailable"));
        };
        exchange(&mut peer, "confirm", Operation::PairConfirm { code })
    })
}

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
    fs::write(project.join(".env.oxidevault"), "SAMPLE={{sample}}\n").expect("synthetic template");
    let (app, cx) = open(path.clone(), profile.clone(), cx);
    let session = app.read_with(cx, |app, _| app.session()).expect("session");
    let selected = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| s.select(Some(selected), cx));
    let expected = session.read_with(cx, |s, _| {
        data_encoding::HEXLOWER.encode(&Sha256::digest(
            s.detail.as_ref().expect("selected fixture entry").password.as_bytes(),
        ))
    });
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(1100.)));
    cx.dispatch_action(actions::LocalAccess);
    click("access-enable", cx);
    click("access-project", cx);
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories);
        Some(vec![project.clone()])
    });
    draw(cx);
    click("access-alias", cx);
    cx.simulate_input("sample");
    click("access-password", cx);
    click("access-save-binding", cx);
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
    let mut pairing = Command::new(&cli)
        .arg("pair")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("OXIDEVAULT_ACCESS_DIR", &profile)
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
    writeln!(pairing.stdin.take().expect("pairing stdin"), "{code}").expect("enter matching code");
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
            },
        )?;
        assert!(matches!(authenticated, Outcome::Success(ResultBody::Authenticated)));
        exchange(
            &mut stream,
            "check",
            Operation::CheckBindings {
                project: query_project.to_str().expect("test path").into(),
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
         assert os.environ['CALLER'] == 'synthetic'\n\
         sys.exit(29)\n"
    );
    fs::write(&script, script_source).expect("write test child");
    let mut allowed = start_cli(&cli, &profile, &project, &script);
    wait_for("access-allow", cx);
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
    let mut native = terminal(&cli, &profile, &project)
        .env("SAMPLE", "should-be-overridden")
        .env("OV_TEST_FINGERPRINT", fingerprint)
        .args(["run", "--"])
        .arg(probe)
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
    let mut denied = start_cli(&cli, &profile, &project, &script);
    wait_for("access-deny", cx);
    click("access-deny", cx);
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
    assert_eq!(output.stderr, b"oxidevault-cli: desktop unavailable\n");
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
    assert_eq!(
        output.stderr,
        b"oxidevault-cli: result exceeds the local message limit\n"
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
