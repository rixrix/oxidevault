//! Verify role separation, ticket lifetime and revocation against the real desktop
//! consent UI and authenticated socket with a disposable KDBX.

#![cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]

use std::fs;
use std::io;
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{TestAppContext, VisualTestContext};
use oxidevault_access::protocol::{self, Bearer, Code, Operation, Outcome, Request, ResultBody, Role};
use oxidevault_access::transport;
use oxidevault_app::{actions, prefs};

#[path = "support/access_ui.rs"]
mod access_ui;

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
        },
        cx,
    )
}

#[gpui::test]
fn role_ticket_and_revocation_survive_a_new_listener(cx: &mut TestAppContext) {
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
    let (_app, cx) = access_ui::open(vault.clone(), root, cx);
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(1200.)));
    cx.dispatch_action(actions::LocalAccess);
    access_ui::click("access-enable", cx);
    access_ui::click("access-pair-browser", cx);
    let first = Peer::open(&ipc);
    let Outcome::Success(ResultBody::PairCode { code }) =
        first.exchange(Operation::PairBegin { role: Role::Browser }, cx)
    else {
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
        Outcome::Success(ResultBody::Authenticated)
    ));
    assert!(matches!(
        browser.exchange(
            Operation::CheckBindings {
                project: temp.path().to_str().expect("test path").into()
            },
            cx
        ),
        Outcome::Failure(Code::WrongCapability)
    ));
    browser.send(Operation::PrepareFill {
        tab_id: 1,
        document_id: "d1".into(),
        origin: "https://login.example.com".into(),
        action: "https://login.example.com/login".into(),
        nonce: "n1".into(),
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
        Outcome::Success(ResultBody::Authenticated)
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
    access_ui::click("access-revoke-0", cx);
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
