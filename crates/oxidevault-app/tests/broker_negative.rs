//! Verify role separation, ticket lifetime and revocation against the real desktop
//! consent UI and authenticated socket with a disposable KDBX.
//!
//! @see docs/specs/300-local-access/spec.md [FR-3]
//! @see docs/specs/300-local-access/design.md [DES-WIRE]
//! @see docs/specs/320-approvals/spec.md [FR-6]
//! @see docs/specs/320-approvals/design.md [DES-SCOPE]

#![cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]

use std::fs;
use std::io;
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{TestAppContext, VisualTestContext};
use oxidevault_access::protocol::{self, Bearer, Code, FillFields, Operation, Outcome, Request, ResultBody, Role};
use oxidevault_access::transport;
use oxidevault_app::{actions, prefs};

#[path = "support/access_flow.rs"]
mod access_flow;
#[path = "support/access_ui.rs"]
mod access_ui;

/// The preferences override is one per process, so the tests here take turns.
static PREFS: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Peer {
    requests: mpsc::Sender<Operation>,
    replies: mpsc::Receiver<io::Result<Outcome>>,
}

impl Peer {
    fn open(ipc: &Path) -> Self {
        let mut stream = transport::connect(ipc).expect("connect real local transport");
        stream
            .set_read_timeout(Some(Duration::from_secs(12)))
            .expect("bound worker I/O");
        let (tx, rx) = mpsc::channel();
        let (reply, frames) = mpsc::channel();
        thread::spawn(move || {
            for (seq, operation) in rx.into_iter().enumerate() {
                let exchange = (|| {
                    let req = Request::new(&format!("r{seq}"), operation)?;
                    protocol::write_request(&mut stream, &req)?;
                    let result = protocol::read_reply(&mut stream)?;
                    assert_eq!(result.id(), req.id());
                    Ok(result.into_outcome())
                })();
                let ended = exchange.is_err();
                if reply.send(exchange).is_err() || ended {
                    break;
                }
            }
        });
        Self {
            requests: tx,
            replies: frames,
        }
    }

    fn send(&self, op: Operation) {
        self.requests.send(op).expect("worker receives operation");
    }

    fn next(&self, cx: &mut VisualTestContext) -> Outcome {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            match self.replies.try_recv() {
                Ok(result) => return result.expect("desktop reply"),
                Err(mpsc::TryRecvError::Disconnected) => panic!("worker exited before replying"),
                Err(mpsc::TryRecvError::Empty) => {}
            }
            assert!(Instant::now() < end, "desktop request deadline");
            cx.background_executor.advance_clock(Duration::from_millis(50));
            access_ui::draw(cx);
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn exchange(&self, op: Operation, cx: &mut VisualTestContext) -> Outcome {
        self.send(op);
        self.next(cx)
    }
}

fn authenticate(peer: &Peer, token: &Bearer, role: Role, cx: &mut VisualTestContext) -> Outcome {
    peer.exchange(
        Operation::Authenticate {
            role,
            bearer: Bearer::new(token.expose().to_owned()).expect("synthetic enrollment"),
            build: "synthetic-build".into(),
        },
        cx,
    )
}

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
#[gpui::test]
fn role_ticket_and_revocation_survive_a_new_listener(cx: &mut TestAppContext) {
    let _guard = PREFS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::Builder::new()
        .prefix("ov-neg-")
        .tempdir_in("/private/tmp")
        .expect("private runtime");
    let root = temp.path().join("private");
    let ipc = root.join("ipc");
    let vault = temp.path().join("fixture.kdbx");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
    let original = fs::read(source).expect("read synthetic vault");
    fs::write(&vault, &original).expect("write fixture");
    prefs::set_file_override(temp.path().join("prefs"));
    let (app, cx) = access_ui::open(vault.clone(), root, cx);
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(1200.)));
    cx.dispatch_action(actions::LocalAccess);
    access_ui::click("access-enable", cx);
    access_ui::click("access-pair-browser", cx);
    let first = Peer::open(&ipc);
    let Outcome::Success(ResultBody::PairCode { code }) = first.exchange(
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Browser,
            label: Some("firefox".into()),
        },
        cx,
    ) else {
        panic!("expected comparison code")
    };
    // A separate connection cannot confirm even when it knows the comparison code.
    let intruder = Peer::open(&ipc);
    assert!(matches!(
        intruder.exchange(Operation::PairConfirm { code: code.clone() }, cx),
        Outcome::Failure(Code::Denied)
    ));
    drop(intruder);
    first.send(Operation::PairConfirm { code });
    access_ui::wait_for("access-allow", cx);
    access_ui::click("access-allow", cx);
    let Outcome::Success(ResultBody::Paired { bearer }) = first.next(cx) else {
        panic!("expected enrolled peer")
    };
    drop(first);

    let wrong = Peer::open(&ipc);
    assert!(matches!(
        authenticate(&wrong, &bearer, Role::Terminal, cx),
        Outcome::Failure(Code::Unpaired)
    ));
    drop(wrong);
    let browser = Peer::open(&ipc);
    assert!(matches!(
        authenticate(&browser, &bearer, Role::Browser, cx),
        Outcome::Success(ResultBody::Session { .. })
    ));
    assert!(matches!(
        browser.exchange(
            Operation::CheckBindings {
                project: temp.path().to_str().expect("test path").into(),
                environment: None,
            },
            cx
        ),
        Outcome::Failure(Code::WrongCapability)
    ));
    // Use the desktop controls for each request, then check the decoded
    // answer without printing any field contents. A new connection owns each ticket.
    for fields in [FillFields::Username, FillFields::Password, FillFields::Both] {
        let client = Peer::open(&ipc);
        assert!(matches!(
            authenticate(&client, &bearer, Role::Browser, cx),
            Outcome::Success(_)
        ));
        client.send(Operation::PrepareFill {
            tab_id: 3,
            document_id: "step".into(),
            origin: "https://login.example.com".into(),
            action: "https://login.example.com".into(),
            nonce: "step".into(),
            fields,
        });
        access_ui::wait_for("access-login-0", cx);
        let expected = match fields {
            FillFields::Both => "Fields: username and password",
            FillFields::Username => "Field: username only",
            FillFields::Password => "Field: password only",
        };
        let detail = |index| app.read_with(cx, |app, cx| app.access_text(&format!("approval-detail-{index}"), cx));
        assert_eq!(detail(3).as_deref(), Some(expected));
        assert_eq!(detail(1).as_deref(), Some("The page’s own scripts handle this login."));
        access_ui::click("access-login-0", cx);
        access_ui::click("access-allow", cx);
        let Outcome::Success(ResultBody::Ticket { ticket }) = client.next(cx) else {
            panic!("expected approved step")
        };
        let Outcome::Success(body) = client.exchange(Operation::RedeemFill { ticket: ticket.clone() }, cx) else {
            panic!("expected login step")
        };
        assert!(matches!(
            client.exchange(Operation::RedeemFill { ticket }, cx),
            Outcome::Failure(Code::Replay)
        ));
        assert!(fields.admits(&body), "only the approved fields may leave the desktop");
    }
    browser.send(Operation::PrepareFill {
        tab_id: 1,
        document_id: "d1".into(),
        origin: "https://login.example.com".into(),
        action: "https://login.example.com/login".into(),
        nonce: "n1".into(),
        fields: FillFields::Both,
    });
    access_ui::wait_for("access-login-0", cx);
    access_ui::click("access-login-0", cx);
    access_ui::click("access-allow", cx);
    let Outcome::Success(ResultBody::Ticket { ticket }) = browser.next(cx) else {
        panic!("expected single-use fill ticket")
    };
    let other = Peer::open(&ipc);
    assert!(matches!(
        authenticate(&other, &bearer, Role::Browser, cx),
        Outcome::Success(ResultBody::Session { .. })
    ));
    assert!(matches!(
        other.exchange(Operation::RedeemFill { ticket: ticket.clone() }, cx),
        Outcome::Failure(Code::Replay)
    ));
    // A denied cross-connection attempt cannot consume the owner's ticket.
    assert!(matches!(
        browser.exchange(Operation::RedeemFill { ticket: ticket.clone() }, cx),
        Outcome::Success(ResultBody::Login { .. })
    ));
    assert!(matches!(
        browser.exchange(Operation::RedeemFill { ticket: ticket.clone() }, cx),
        Outcome::Failure(Code::Replay)
    ));
    browser.send(Operation::PrepareFill {
        tab_id: 2,
        document_id: "d2".into(),
        origin: "https://login.example.com".into(),
        action: "https://login.example.com/login".into(),
        nonce: "n2".into(),
        fields: FillFields::Both,
    });
    access_ui::wait_for("access-login-0", cx);
    access_ui::click("access-login-0", cx);
    access_ui::click("access-allow", cx);
    let Outcome::Success(ResultBody::Ticket { ticket: expiring }) = browser.next(cx) else {
        panic!("expected expiring ticket")
    };
    cx.background_executor.advance_clock(Duration::from_secs(21));
    access_ui::draw(cx);
    // A timer may already have removed the expired ticket. Neither path can release fields.
    assert!(matches!(
        browser.exchange(Operation::RedeemFill { ticket: expiring }, cx),
        Outcome::Failure(Code::Expired | Code::Replay)
    ));
    drop(other);
    drop(browser);
    access_ui::click("access-tab-clients", cx);
    assert_eq!(
        app.read_with(cx, |app, cx| app.access_text("client-label-0", cx))
            .as_deref(),
        Some("firefox")
    );
    access_flow::confirm("access-revoke-0", cx);
    access_ui::click("access-disable", cx);
    assert!(transport::connect(&ipc).is_err());
    access_ui::click("access-enable", cx);
    let returned = Peer::open(&ipc);
    assert!(matches!(
        authenticate(&returned, &bearer, Role::Browser, cx),
        Outcome::Failure(Code::Unpaired)
    ));
    assert!(matches!(
        returned.exchange(Operation::RedeemFill { ticket }, cx),
        Outcome::Failure(Code::Unpaired)
    ));
    assert_eq!(fs::read(vault).expect("vault bytes after read-only requests"), original);
}

fn check(project: &Path, environment: Option<&str>) -> Operation {
    Operation::CheckBindings {
        project: project.to_str().expect("test path").into(),
        environment: environment.map(str::to_owned),
    }
}

fn show(project: &Path, environment: Option<&str>) -> Operation {
    Operation::ShowProject {
        project: project.to_str().expect("test path").into(),
        environment: environment.map(str::to_owned),
    }
}

// @see docs/specs/320-approvals/spec.md [FR-6]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
#[gpui::test]
fn environments_and_project_requests_are_scoped_over_the_real_socket(cx: &mut TestAppContext) {
    let _guard = PREFS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::Builder::new()
        .prefix("ov-env-")
        .tempdir_in("/private/tmp")
        .expect("private runtime");
    let root = temp.path().join("private");
    let ipc = root.join("ipc");
    let vault = temp.path().join("fixture.kdbx");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
    let original = fs::read(source).expect("read synthetic vault");
    fs::write(&vault, &original).expect("write fixture");
    fs::create_dir(temp.path().join("project")).expect("project");
    let project = temp.path().join("project").canonicalize().expect("canonical project");
    fs::write(project.join(".env.oxidevault"), "SAMPLE={{sample}}\n").expect("default template");
    fs::write(project.join(".env.oxidevault.staging"), "SAMPLE={{sample}}\n").expect("staging template");
    let absent = temp.path().join("absent");
    prefs::set_file_override(temp.path().join("prefs"));
    let (app, cx) = access_ui::open(vault.clone(), root, cx);
    let session = app.read_with(cx, |app, _| app.session()).expect("session");
    let selected = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| s.select(Some(selected), cx));
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(1200.)));
    cx.dispatch_action(actions::LocalAccess);
    access_ui::click("access-enable", cx);
    access_ui::click("access-pair-terminal", cx);
    let first = Peer::open(&ipc);
    // Without a pair, a project request is refused and nothing is shown.
    assert!(matches!(
        first.exchange(show(&absent, None), cx),
        Outcome::Failure(Code::Unpaired)
    ));
    let Outcome::Success(ResultBody::PairCode { code }) = first.exchange(
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Terminal,
            label: None,
        },
        cx,
    ) else {
        panic!("expected comparison code")
    };
    first.send(Operation::PairConfirm { code });
    access_ui::wait_for("access-allow", cx);
    access_ui::click("access-allow", cx);
    let Outcome::Success(ResultBody::Paired { bearer }) = first.next(cx) else {
        panic!("expected enrolled terminal")
    };
    drop(first);

    let terminal = Peer::open(&ipc);
    assert!(matches!(
        authenticate(&terminal, &bearer, Role::Terminal, cx),
        Outcome::Success(ResultBody::Session { .. })
    ));
    // The folder has templates but no binding and was never added, so it is not read.
    for environment in [None, Some("staging")] {
        assert!(matches!(
            terminal.exchange(check(&project, environment), cx),
            Outcome::Failure(Code::MissingBinding)
        ));
    }
    // A folder that does not exist is accepted for display, which releases nothing.
    assert!(matches!(
        terminal.exchange(show(&absent, Some("staging")), cx),
        Outcome::Success(ResultBody::Shown)
    ));
    assert!(matches!(
        terminal.exchange(show(&project, None), cx),
        Outcome::Failure(Code::Busy)
    ));
    assert!(matches!(
        terminal.exchange(show(Path::new("/synthetic/../project"), None), cx),
        Outcome::Failure(Code::InvalidRequest)
    ));
    drop(terminal);

    // Bind the alias for the default environment through the desktop controls.
    let title = session.read_with(cx, |s, _| s.results[0].title.clone());
    access_flow::add_project(&project, None, cx);
    access_flow::bind("sample", &title, "Password", cx);
    assert!(access_flow::shown("alias-state-sample-ready", cx));

    let terminal = Peer::open(&ipc);
    assert!(matches!(
        authenticate(&terminal, &bearer, Role::Terminal, cx),
        Outcome::Success(ResultBody::Session { .. })
    ));
    let Outcome::Success(ResultBody::Bindings { bindings }) = terminal.exchange(check(&project, None), cx) else {
        panic!("default readiness")
    };
    assert_eq!(bindings.get("sample"), Some(&protocol::BindingState::Ready));
    // The default binding answers for the default template only.
    assert!(matches!(
        terminal.exchange(check(&project, Some("staging")), cx),
        Outcome::Failure(Code::MissingBinding)
    ));
    // The earlier connection closed. It no longer holds the pair slot.
    let staging = || Operation::Launch {
        masking: oxidevault_access::protocol::Masking::Off,
        project: project.to_str().expect("test path").into(),
        environment: Some("staging".into()),
        executable: "/bin/echo".into(),
        argv: vec![],
    };
    assert!(matches!(
        terminal.exchange(staging(), cx),
        Outcome::Failure(Code::MissingBinding)
    ));
    assert!(matches!(
        terminal.exchange(show(&absent, Some("staging")), cx),
        Outcome::Success(ResultBody::Shown)
    ));
    assert!(matches!(terminal.exchange(staging(), cx), Outcome::Failure(Code::Busy)));
    // Showing a known project needs no prompt, even with this new request pending.
    assert!(matches!(
        terminal.exchange(show(&project, None), cx),
        Outcome::Success(ResultBody::Shown)
    ));
    assert!(matches!(
        terminal.exchange(show(&project, Some("staging")), cx),
        Outcome::Failure(Code::Busy)
    ));
    // Disabling drops the request, so the pair may ask again afterwards.
    drop(terminal);
    access_ui::click("access-disable", cx);
    access_ui::click("access-enable", cx);
    let terminal = Peer::open(&ipc);
    assert!(matches!(
        authenticate(&terminal, &bearer, Role::Terminal, cx),
        Outcome::Success(ResultBody::Session { .. })
    ));
    // With no request pending, the staging run reaches the binding check: the default
    // binding does not answer for the staging template.
    assert!(matches!(
        terminal.exchange(staging(), cx),
        Outcome::Failure(Code::MissingBinding)
    ));
    assert!(matches!(
        terminal.exchange(show(&project, Some("staging")), cx),
        Outcome::Success(ResultBody::Shown)
    ));
    let journal = fs::read_to_string(temp.path().join("private/policy.log")).expect("journal");
    let state: serde_json::Value = serde_json::from_str(journal.lines().last().expect("state")).expect("valid state");
    let kinds: Vec<_> = state["events"]
        .as_array()
        .expect("events")
        .iter()
        .filter_map(|event| event["admin"]["kind"].as_str())
        .collect();
    assert_eq!(kinds, ["enable", "pair", "bind", "disable", "enable"]);
    assert_eq!(fs::read(vault).expect("vault bytes after read-only requests"), original);
}
