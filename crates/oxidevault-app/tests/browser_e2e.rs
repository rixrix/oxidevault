//! Real Chromium action, packaged extension files, compiled native host, protected local IPC,
//! GPUI controls and one synthetic KDBX. The browser and app each get a temporary profile.
#![cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]

#[path = "support/access_ui.rs"]
mod access_ui;

use std::env;
use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, Command as Process, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{TestAppContext, VisualTestContext};
use oxidevault_app::{actions, prefs};
use oxidevault_core::{Command, Credentials, EntryEdit, Outcome, VaultService};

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

#[gpui::test]
#[ignore = "requires Playwright Chromium, OpenSSL, a compiled native host and local IPC"]
fn browser_fills_once_through_the_desktop(cx: &mut TestAppContext) {
    let temporary = tempfile::Builder::new()
        .prefix("ov-browser-")
        .tempdir_in("/private/tmp")
        .expect("disposable paths");
    let root = temporary.path().join("access");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let host = env::var_os("OXIDEVAULT_NATIVE_HOST")
        .map(|path| workspace.join(path))
        .unwrap_or_else(|| workspace.join("target/debug/oxidevault-native-host"));
    let mut browser = Browser(
        Process::new(env::var_os("OXIDEVAULT_TEST_NODE").unwrap_or_else(|| "node".into()))
            .arg(workspace.join("extensions/browser/tests/desktop-smoke.mjs"))
            .arg(host.canonicalize().expect("build oxidevault-native-host"))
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
    access_ui::wait_for("access-login-0", cx);
    access_ui::click("access-login-0", cx);
    access_ui::click("access-allow", cx);
    assert_eq!(next(&rx, cx), "filled");
    wait_history(&root, "delivered", Some("filled"), cx);
    writeln!(input, "second fill").expect("begin cancellation scenario");
    assert_eq!(next(&rx, cx), "cold worker requested fill");
    access_ui::wait_for("access-login-0", cx);
    writeln!(input, "replace document").expect("replace original document while prompt is open");
    assert_eq!(next(&rx, cx), "replaced");
    access_ui::click("access-login-0", cx);
    access_ui::click("access-allow", cx);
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
