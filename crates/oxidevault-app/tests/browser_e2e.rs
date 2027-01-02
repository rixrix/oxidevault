//! Real Chromium action, built Chromium extension output, compiled native host, protected local IPC,
//! GPUI controls and one synthetic KDBX. The browser and app each get a temporary profile.
//!
//! @see docs/specs/430-browser-fill/spec.md [FR-1]
//! @see docs/specs/430-browser-fill/design.md [DES-OVR]
//! @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5]
//! @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
#![cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]

#[path = "support/access_flow.rs"]
mod access_flow;
#[path = "support/access_ui.rs"]
mod access_ui;

use std::env;
use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{TestAppContext, VisualTestContext};
use oxidevault_access::protocol::{self, Operation, Request, ResultBody, Role};
use oxidevault_access::{credential, transport};
use oxidevault_app::{actions, prefs};
use oxidevault_core::{Command, Credentials, EntryEdit, Outcome, VaultService};

/// Each test here owns a browser, a desktop window and the process-wide preferences
/// override, so they run one at a time.
static DESKTOP: Mutex<()> = Mutex::new(());

struct Browser(Child);
impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn next(receiver: &mpsc::Receiver<String>, cx: &mut VisualTestContext) -> String {
    let deadline = Instant::now() + Duration::from_secs(14);
    while Instant::now() < deadline {
        match receiver.try_recv() {
            Ok(line) => return line,
            Err(mpsc::TryRecvError::Disconnected) => panic!("browser fixture exited"),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        cx.background_executor.advance_clock(Duration::from_millis(50));
        access_ui::draw(cx);
        thread::sleep(Duration::from_millis(5));
    }
    panic!("browser did not reach its next verification stage");
}

fn wait_history(root: &Path, expected: &str, receipt: Option<&str>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let log = fs::read_to_string(root.join("policy.log")).expect("read actual desktop access journal");
        assert!(
            !log.contains("synthetic-user") && !log.contains("synthetic-password"),
            "synthetic credential appeared in the access journal"
        );
        let last: serde_json::Value =
            serde_json::from_str(log.lines().last().expect("journal snapshot")).expect("journal JSON");
        if last["events"]
            .as_array()
            .expect("recorded access events")
            .iter()
            .any(|event| {
                event["operation"] == "fill" && event["outcome"] == expected && event["receipt"].as_str() == receipt
            })
        {
            return;
        }
        cx.background_executor.advance_clock(Duration::from_millis(50));
        access_ui::draw(cx);
        thread::sleep(Duration::from_millis(5));
    }
    panic!("access journal did not record the expected {expected} fill outcome");
}

fn make_vault(path: &Path, origin: &str) {
    let mut service = VaultService::create(
        path,
        Credentials::password("ov-fixture-password".to_owned().into()),
        "Browser E2E",
    )
    .expect("create synthetic vault");
    let Outcome::Tree(root) = service.execute(Command::Tree).expect("root group") else {
        panic!("missing root group");
    };
    service
        .execute(Command::CreateEntry {
            group: root.id,
            edit: EntryEdit {
                title: "Browser E2E login".into(),
                username: "synthetic-user".into(),
                password: "synthetic-password".to_owned().into(),
                url: format!("{origin}/login"),
                ..Default::default()
            },
        })
        .expect("add disposable login");
    service.execute(Command::Save).expect("save disposable vault");
}

/// In bundle qualification, all clients come from the selected package.
fn client_binary(workspace: &Path, variable: &str, name: &str) -> PathBuf {
    let path = if let Some(bundle) = env::var_os("OXIDEVAULT_TEST_BUNDLE") {
        let bundle = PathBuf::from(bundle);
        assert!(
            bundle.is_absolute(),
            "OXIDEVAULT_TEST_BUNDLE must be an absolute .app path"
        );
        bundle.join("Contents/MacOS").join(name)
    } else if let Some(path) = env::var_os(variable) {
        workspace.join(path)
    } else {
        workspace.join("target/debug").join(name)
    };
    path.canonicalize()
        .unwrap_or_else(|_| panic!("missing test binary at {}", path.display()))
}

// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
#[gpui::test]
#[ignore = "requires Playwright Chromium, OpenSSL, the built Chromium extension, a compiled native host and local IPC"]
fn browser_fills_once_through_the_desktop(cx: &mut TestAppContext) {
    let _one_at_a_time = DESKTOP.lock().unwrap_or_else(PoisonError::into_inner);
    let temporary = tempfile::Builder::new()
        .prefix("ov-browser-")
        .tempdir_in("/private/tmp")
        .expect("disposable paths");
    let root = temporary.path().join("access");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let host = client_binary(&workspace, "OXIDEVAULT_NATIVE_HOST", "oxidevault-native-host");
    let mut browser = Browser(
        Process::new(env::var_os("OXIDEVAULT_TEST_NODE").unwrap_or_else(|| "node".into()))
            .arg(workspace.join("extensions/browser/tests/desktop-smoke.mjs"))
            .arg(host)
            .arg(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("launch browser fixture"),
    );
    let lines = browser.0.stdout.take().expect("coordination pipe");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(lines).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let message = rx.recv_timeout(Duration::from_secs(25)).expect("loopback HTTPS origin");
    let port: u16 = message
        .strip_prefix("origin https://127.0.0.1:")
        .and_then(|p| p.parse().ok())
        .expect("ephemeral port");
    let path = temporary.path().join("sample.kdbx");
    make_vault(&path, &format!("https://127.0.0.1:{port}"));
    let before = fs::read(&path).expect("fixture bytes");
    prefs::set_file_override(temporary.path().join("prefs.conf"));
    let (app, cx) = access_ui::open(path.clone(), root.clone(), cx);
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(1100.)));
    cx.dispatch_action(actions::LocalAccess);
    access_ui::click("access-enable", cx);
    access_ui::click("access-pair-browser", cx);
    let input = browser.0.stdin.as_mut().expect("browser controls");
    writeln!(input, "enroll").expect("request fresh pairing");
    let challenge = next(&rx, cx);
    let code = challenge.strip_prefix("code ").expect("browser comparison code");
    access_ui::wait_for("pairing-code", cx);
    assert!(
        app.read_with(cx, |app, cx| app.displayed_pairing_code_matches(code, cx)),
        "desktop and browser must display the same challenge"
    );
    writeln!(input, "confirm").expect("confirm browser comparison");
    access_ui::wait_for("access-allow", cx);
    access_ui::click("access-allow", cx);
    assert_eq!(next(&rx, cx), "requested login");
    access_ui::wait_for("access-login-0", cx);
    access_ui::click("access-login-0", cx);
    access_ui::click("access-allow", cx);
    assert_eq!(next(&rx, cx), "filled");
    wait_history(&root, "delivered", Some("filled"), cx);
    writeln!(input, "login steps").expect("begin login steps");
    for shape in ["username", "password", "formless"] {
        assert_eq!(next(&rx, cx), format!("requested {shape}"));
        access_ui::wait_for("access-login-0", cx);
        access_ui::click("access-login-0", cx);
        access_ui::click("access-allow", cx);
        assert_eq!(next(&rx, cx), shape);
        writeln!(input, "next step").expect("continue");
    }
    writeln!(input, "second fill").expect("begin cancellation scenario");
    assert_eq!(next(&rx, cx), "cold worker requested fill");
    access_ui::wait_for("access-login-0", cx);
    writeln!(input, "replace document").expect("replace original document while prompt is open");
    assert_eq!(next(&rx, cx), "replaced");
    // The extension ends the request as soon as the page it was made for is gone, so the
    // desktop withdraws the card by itself and there is nothing left to approve.
    access_ui::wait_gone("access-login-0", cx);
    assert_eq!(next(&rx, cx), "cancelled");
    wait_history(&root, "cancelled", None, cx);
    writeln!(input, "drop receipt").expect("exercise loss of acknowledgement");
    assert_eq!(next(&rx, cx), "dropping receipt");
    access_ui::wait_for("access-login-0", cx);
    access_ui::click("access-login-0", cx);
    access_ui::click("access-allow", cx);
    assert_eq!(next(&rx, cx), "received without ack");
    wait_history(&root, "unknown", None, cx);
    drop(browser.0.stdin.take());
    assert!(browser.0.wait().expect("browser exits").success());
    assert_eq!(fs::read(path).expect("vault after fill"), before);
}

/// The fill events of the newest journal snapshot. Panics if the journal holds any marker.
fn fill_outcomes(root: &Path, markers: &[String]) -> Vec<(String, Option<String>)> {
    let log = fs::read_to_string(root.join("policy.log")).expect("read actual desktop access journal");
    assert!(
        markers.iter().all(|marker| !log.contains(marker.as_str())),
        "a synthetic marker appeared in the access journal"
    );
    let last: serde_json::Value =
        serde_json::from_str(log.lines().last().expect("journal snapshot")).expect("journal JSON");
    last["events"]
        .as_array()
        .expect("recorded access events")
        .iter()
        .filter(|event| event["operation"] == "fill")
        .map(|event| {
            (
                event["outcome"].as_str().unwrap_or_default().to_owned(),
                event["receipt"].as_str().map(str::to_owned),
            )
        })
        .collect()
}

/// Wait until the journal's fill events are exactly `expected`, oldest first.
fn wait_fills(root: &Path, expected: &[(&str, Option<&str>)], markers: &[String], cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let fills = fill_outcomes(root, markers);
        if fills.len() == expected.len()
            && fills
                .iter()
                .zip(expected)
                .all(|(seen, want)| seen.0 == want.0 && seen.1.as_deref() == want.1)
        {
            return;
        }
        cx.background_executor.advance_clock(Duration::from_millis(50));
        access_ui::draw(cx);
        thread::sleep(Duration::from_millis(5));
    }
    panic!("access journal did not record the expected fill outcomes {expected:?}");
}

/// One login per scenario, each on its own origin, so the desktop offers exactly one.
fn make_leak_vault(path: &Path, origins: &[&str], cases: &serde_json::Value) -> Vec<String> {
    let mut service = VaultService::create(
        path,
        Credentials::password("ov-fixture-password".to_owned().into()),
        "Browser leak matrix",
    )
    .expect("create synthetic vault");
    let Outcome::Tree(root) = service.execute(Command::Tree).expect("root group") else {
        panic!("missing root group");
    };
    let mut markers = Vec::new();
    for (scenario, origin) in ["allow", "deny", "navigation"].into_iter().zip(origins) {
        let field = |name: &str| {
            cases[scenario][name]
                .as_str()
                .expect("marker for the scenario")
                .to_owned()
        };
        let (username, password) = (field("username"), field("password"));
        markers.extend([username.clone(), password.clone()]);
        service
            .execute(Command::CreateEntry {
                group: root.id,
                edit: EntryEdit {
                    title: format!("Leak matrix {scenario}"),
                    username,
                    password: password.into(),
                    url: format!("{origin}/login"),
                    ..Default::default()
                },
            })
            .expect("add disposable login");
    }
    service.execute(Command::Save).expect("save disposable vault");
    markers
}

/// Enroll the terminal used by the status collector through the same broker as the browser.
fn enroll_terminal(root: &Path, cx: &mut VisualTestContext) {
    access_ui::click("access-pair-terminal", cx);
    let root = root.to_owned();
    let terminal = thread::spawn(move || {
        let mut socket = transport::connect(&root.join("ipc")).expect("disposable desktop socket");
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("set the test socket timeout");
        let mut request = |id, operation| {
            let request = Request::new(id, operation).expect("valid test request");
            protocol::write_request(&mut socket, &request).expect("send enrollment request");
            let reply = protocol::read_reply(&mut socket).expect("enrollment reply");
            assert_eq!(reply.id(), id);
            reply.into_outcome()
        };
        let protocol::Outcome::Success(ResultBody::PairCode { code }) = request(
            "begin",
            Operation::PairBegin {
                pairing_use: None,
                role: Role::Terminal,
                label: None,
            },
        ) else {
            panic!("expected a pairing challenge")
        };
        let protocol::Outcome::Success(ResultBody::Paired { bearer }) =
            request("confirm", Operation::PairConfirm { code })
        else {
            panic!("terminal enrollment failed")
        };
        credential::save(&root, &bearer).expect("store disposable terminal pair");
    });
    access_ui::wait_for("access-allow", cx);
    access_ui::click("access-allow", cx);
    terminal.join().expect("terminal enrolled");
}

/// Allow, Deny and navigation during approval for one browser, with every listed surface
/// inspected after each. Only the private coordination pipe carries fixture values.
fn leak_matrix(browser_name: &str, cx: &mut TestAppContext) {
    let _one_at_a_time = DESKTOP.lock().unwrap_or_else(PoisonError::into_inner);
    let temporary = tempfile::Builder::new()
        .prefix("ov-leak-")
        .tempdir_in("/private/tmp")
        .expect("disposable paths");
    let root = temporary.path().join("access");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut browser = Browser(
        Process::new(env::var_os("OXIDEVAULT_TEST_NODE").unwrap_or_else(|| "node".into()))
            .arg(workspace.join("extensions/browser/tests/leak-desktop.mjs"))
            .arg(browser_name)
            .arg(client_binary(
                &workspace,
                "OXIDEVAULT_NATIVE_HOST",
                "oxidevault-native-host",
            ))
            .arg(&root)
            .arg(client_binary(&workspace, "OV_TEST_CLI", "oxidevault-cli"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("launch browser fixture"),
    );
    let lines = browser.0.stdout.take().expect("coordination pipe");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(lines).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let message = rx.recv_timeout(Duration::from_secs(90)).unwrap_or_else(|error| {
        panic!("the {browser_name} qualification requires a running supported browser: {error}")
    });
    let origins: Vec<&str> = message
        .strip_prefix("origins ")
        .expect("loopback HTTPS origins")
        .split(' ')
        .collect();
    assert_eq!(origins.len(), 3);
    let cases: serde_json::Value = serde_json::from_str(
        &rx.recv_timeout(Duration::from_secs(5))
            .expect("receive private fixture values"),
    )
    .expect("synthetic case definitions");
    let path = temporary.path().join("sample.kdbx");
    let markers = make_leak_vault(&path, &origins, &cases);
    let before = fs::read(&path).expect("fixture bytes");
    prefs::set_file_override(temporary.path().join("prefs.conf"));
    let (app, cx) = access_ui::open(path.clone(), root.clone(), cx);
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(1100.)));
    cx.dispatch_action(actions::LocalAccess);
    access_ui::click("access-enable", cx);
    enroll_terminal(&root, cx);
    let project = temporary.path().join("terminal-scratch");
    fs::write(project.join(".env.oxidevault"), "PROBE={{probe}}\n").expect("diagnostics template");
    access_flow::add_project(&project, None, cx);
    access_flow::bind("probe", "Leak matrix allow", "Password", cx);
    access_ui::click("access-tab-clients", cx);
    access_ui::click("access-pair-browser", cx);
    let input = browser.0.stdin.as_mut().expect("browser controls");
    writeln!(input, "enroll").expect("request fresh pairing");
    let challenge = next(&rx, cx);
    let code = challenge.strip_prefix("code ").expect("browser comparison code");
    access_ui::wait_for("pairing-code", cx);
    assert!(
        app.read_with(cx, |app, cx| app.displayed_pairing_code_matches(code, cx)),
        "desktop and browser must display the same challenge"
    );
    writeln!(input, "confirm").expect("confirm browser comparison");
    access_ui::wait_for("access-allow", cx);
    access_ui::click("access-allow", cx);

    let mut expected: Vec<(&str, Option<&str>)> = Vec::new();
    for (scenario, outcome) in [
        ("allow", ("delivered", Some("filled"))),
        ("deny", ("denied", None)),
        ("navigation", ("cancelled", None)),
    ] {
        assert_eq!(next(&rx, cx), format!("request {scenario}"));
        access_ui::wait_for("access-login-0", cx);
        match scenario {
            "deny" => access_ui::click("access-deny", cx),
            "navigation" => {
                writeln!(input, "navigate").expect("navigate while the prompt is open");
                assert_eq!(next(&rx, cx), "navigated");
                // The extension ends the request when its page navigates, so the desktop
                // withdraws the card and nothing is left to approve.
                access_ui::wait_gone("access-login-0", cx);
            }
            _ => {
                access_ui::click("access-login-0", cx);
                access_ui::click("access-allow", cx);
            }
        }
        assert_eq!(next(&rx, cx), format!("settled {scenario}"));
        expected.push(outcome);
        wait_fills(&root, &expected, &markers, cx);
        writeln!(input, "scan {scenario}").expect("ask for the surface scan");
        assert_eq!(next(&rx, cx), format!("scanned {scenario}"));
    }
    assert_eq!(
        next(&rx, cx),
        "passed",
        "the leak matrix failed: see the table on standard error"
    );
    drop(browser.0.stdin.take());
    assert!(browser.0.wait().expect("browser exits").success());
    assert_eq!(fs::read(path).expect("vault after the matrix"), before);
}

// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
#[gpui::test]
#[ignore = "requires Playwright Chromium, OpenSSL, the built Chromium extension, a compiled native host and terminal client"]
fn chromium_leak_matrix_through_the_desktop(cx: &mut TestAppContext) {
    leak_matrix("chromium", cx);
}

// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
#[gpui::test]
#[ignore = "requires Firefox 153 or later, OpenSSL, the built Firefox extension, a compiled native host and terminal client"]
fn firefox_leak_matrix_through_the_desktop(cx: &mut TestAppContext) {
    leak_matrix("firefox", cx);
}
