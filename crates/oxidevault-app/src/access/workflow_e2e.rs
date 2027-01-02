//! The real terminal, desktop window and broker with a process-local, synthetic GitHub transport.
// @see docs/specs/320-approvals/spec.md [FR-6]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
// @see docs/specs/410-agent-tools/spec.md [FR-6]
// @see docs/specs/410-agent-tools/design.md [DES-LOOKUP]

#[path = "../../tests/support/access_ui.rs"]
mod access_ui;
#[path = "../../tests/support/cli.rs"]
mod cli_artifact;

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::access::BindingPurpose;
use crate::{actions, prefs};
use access_ui::{click, draw, open, wait_for};
use gpui::{TestAppContext, VisualTestContext};
use oxidevault_access::protocol::Code;
use serde_json::json;
use sha2::{Digest as _, Sha256};
const REV: &str = "0123456789abcdef0123456789abcdef01234567";

fn cli(binary: &Path, profile: &Path, project: &Path, args: &[&str]) -> Child {
    Command::new(binary)
        .env_clear()
        .env("OXIDEVAULT_ACCESS_DIR", profile)
        .current_dir(project)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("build oxidevault-cli first")
}
fn poll(cx: &mut VisualTestContext) {
    cx.background_executor.advance_clock(Duration::from_millis(100));
    draw(cx);
    thread::sleep(Duration::from_millis(10));
}
fn result(mut child: Child, cx: &mut VisualTestContext) -> Output {
    for _ in 0..300 {
        if child.try_wait().expect("child status").is_some() {
            return child.wait_with_output().expect("child output");
        }
        poll(cx);
    }
    let _ = child.kill();
    let _ = child.wait();
    panic!("terminal did not return");
}
// @see docs/specs/320-approvals/spec.md [FR-6]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
#[gpui::test]
fn workflow_status_e2e(cx: &mut TestAppContext) {
    let temp = tempfile::Builder::new()
        .prefix("ov-wf-")
        .tempdir_in("/private/tmp")
        .expect("isolated project");
    let binary = cli_artifact::cli_binary(temp.path());
    let path = temp.path().join("test.kdbx");
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
    let original = fs::read(source).expect("synthetic KDBX");
    fs::write(&path, &original).expect("copy fixture");
    let profile = temp.path().join("profile");
    let project = temp.path().join("project");
    fs::create_dir(&project).expect("project");
    fs::write(project.join(".env.oxidevault"), "CI={{ci_status}}\n").expect("synthetic declaration");
    prefs::set_file_override(temp.path().join("prefs.conf"));
    let (app, cx) = open(path.clone(), profile.clone(), cx);
    let session = app.read_with(cx, |a, _| a.session()).expect("opened desktop");
    let entry = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| s.select(Some(entry), cx));
    let expected = session.read_with(cx, |s, _| {
        Sha256::digest(s.detail.as_ref().expect("selected entry").password.as_bytes())
    });
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let observed = requests.clone();
    app.update(cx, |app, _| {
        app.access.fixture_pages(Arc::new(move |route, token| {
            if Sha256::digest(token.as_bytes()) != expected {
                return Err(Code::AuthenticationFailed);
            }
            let mut routes = observed.lock().expect("requests");
            routes.push(route.to_owned());
            let repository_id = if routes.len() == 3 { 999 } else { 11 };
            let body = json!({
                "total_count": 1,
                "workflow_runs": [{
                    "id": 24,
                    "workflow_id": 15,
                    "run_number": 3,
                    "run_attempt": 2,
                    "repository": {"id": repository_id, "full_name": "fixture/sample"},
                    "head_sha": REV,
                    "path": ".github/workflows/check.yml",
                    "status": "completed",
                    "conclusion": "success"
                }]
            });
            Ok((serde_json::to_vec(&body).expect("synthetic workflow response"), false))
        }));
    });
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(1200.)));
    cx.dispatch_action(actions::LocalAccess);
    click("access-enable", cx);
    app.update(cx, |a, cx| {
        let key = a
            .access
            .add_project(session.read(cx), &project, None)
            .expect("add workflow project");
        a.access
            .bind(
                session.read(cx),
                &crate::access::BindingProject::open(&key).expect("open workflow project"),
                "ci_status",
                entry,
                "Password",
                BindingPurpose::Workflow {
                    owner: "fixture".into(),
                    repo: "sample".into(),
                    workflow: "check.yml".into(),
                },
            )
            .expect("create workflow binding");
    });
    click("access-pair-terminal", cx);
    let mut pairing = cli_artifact::pairing_cli(&binary, &profile)
        .current_dir(&project)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start terminal for pairing");
    let mut code = None;
    for _ in 0..250 {
        poll(cx);
        code = app.read_with(cx, |a, _| a.access.pairing_code().map(str::to_owned));
        if code.is_some() {
            break;
        }
    }
    writeln!(
        pairing.stdin.as_mut().expect("pair input"),
        "{}",
        code.expect("desktop code")
    )
    .expect("confirm");
    wait_for("access-allow", cx);
    click("access-allow", cx);
    assert!(result(pairing, cx).status.success());
    let args = ["agent", "workflow-status", "--binding", "ci_status", "--ref", REV];
    let denied = cli(&binary, &profile, &project, &args);
    wait_for("access-deny", cx);
    click("access-deny", cx);
    assert_eq!(result(denied, cx).status.code(), Some(4));
    assert!(requests.lock().expect("provider calls").is_empty());
    for n in 0..3 {
        let child = cli(&binary, &profile, &project, &args);
        wait_for("access-allow", cx);
        click("access-allow", cx);
        let output = result(child, cx);
        if n == 2 {
            assert_eq!(output.status.code(), Some(4));
            assert!(output.stdout.is_empty());
        } else {
            assert!(output.status.success());
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("terminal JSON"),
                json!({"status":"completed","conclusion":"success"})
            );
        }
    }
    let routes = requests.lock().expect("lookup calls");
    assert_eq!(routes.len(), 3);
    assert!(routes[0].contains("/check.yml/runs?"));
    assert!(routes[1..].iter().all(|r| r.contains("/15/runs?")));
    assert_eq!(fs::read(path).expect("vault"), original);
}
