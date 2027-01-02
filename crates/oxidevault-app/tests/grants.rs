//! Approvals for a limited time against the real desktop: the lock, the idle lock, the
//! endpoint and the files, with the real local transport and a disposable vault.
//! Values are compared by digest and never printed.
//!
//! @see docs/specs/320-approvals/spec.md [FR-3]
//! @see docs/specs/320-approvals/design.md [DES-GRANT]
//! @see docs/specs/320-approvals/spec.md [FR-4]
//! @see docs/specs/320-approvals/design.md [DES-LOCK]
#![cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]

use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext, VisualTestContext};
use oxidevault_access::protocol::{self, Bearer, Code, Operation, Outcome, Release, Request, ResultBody, Role};
use oxidevault_access::transport;
use oxidevault_app::app::OxideVault;
use oxidevault_app::session::Session;
use oxidevault_app::{actions, prefs};
use oxidevault_core::{Command as VaultCommand, Credentials, EntryEdit, Outcome as VaultOutcome, VaultService};
use sha2::{Digest as _, Sha256};

#[path = "support/access_flow.rs"]
mod access_flow;
#[path = "support/access_ui.rs"]
mod access_ui;

/// The preferences override is one per process, so the tests here take turns.
static PREFS: std::sync::Mutex<()> = std::sync::Mutex::new(());

const ENTRY: &str = "Synthetic service";
/// User name and password of the entry. Only the password is bound.
const VALUES: [&str; 2] = ["synthetic-service-user-41", "synthetic-service-value-07"];
const KEPT: &str = "synthetic-kept-argument";
const PLAIN: &str = "synthetic-plain-argument";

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
                    Ok(protocol::read_reply(&mut stream)?.into_outcome())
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
            pump(cx);
        }
    }

    fn exchange(&self, op: Operation, cx: &mut VisualTestContext) -> Outcome {
        self.send(op);
        self.next(cx)
    }
}

fn pump(cx: &mut VisualTestContext) {
    cx.background_executor.advance_clock(Duration::from_millis(100));
    access_ui::draw(cx);
    thread::sleep(Duration::from_millis(5));
}

fn digest(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

struct Rig<'a> {
    temp: tempfile::TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
    profile: PathBuf,
    project: PathBuf,
    bearer: Bearer,
    app: Entity<OxideVault>,
    session: Entity<Session>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Rig<'a> {
    /// An unlocked synthetic vault with local access on, one paired terminal and one
    /// project whose only alias is bound to the entry's password.
    fn new(cx: &'a mut TestAppContext) -> Self {
        let guard = PREFS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let temp = tempfile::Builder::new()
            .prefix("ov-grant-")
            .tempdir_in("/private/tmp")
            .expect("short private temporary directory");
        let root = temp.path().canonicalize().expect("canonical temporary directory");
        let (profile, vault, project) = (root.join("profile"), root.join("vault.kdbx"), root.join("project"));
        let mut service = VaultService::create(
            &vault,
            Credentials::password("ov-fixture-password".to_owned().into()),
            "Grant sample",
        )
        .expect("create synthetic vault");
        let VaultOutcome::Tree(tree) = service.execute(VaultCommand::Tree).expect("root group") else {
            panic!("missing root group");
        };
        service
            .execute(VaultCommand::CreateEntry {
                group: tree.id,
                edit: EntryEdit {
                    title: ENTRY.into(),
                    username: VALUES[0].into(),
                    password: VALUES[1].to_owned().into(),
                    ..Default::default()
                },
            })
            .expect("add synthetic entry");
        service.execute(VaultCommand::Save).expect("save synthetic vault");
        drop(service);
        prefs::set_file_override(root.join("prefs.conf"));
        let (app, cx) = access_ui::open(vault, profile.clone(), cx);
        let session = app.read_with(cx, |app, _| app.session()).expect("session");
        cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(2000.)));
        cx.dispatch_action(actions::LocalAccess);
        access_ui::click("access-enable", cx);
        access_ui::click("access-pair-terminal", cx);
        let first = Peer::open(&profile.join("ipc"));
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
            panic!("expected enrolled peer")
        };
        fs::create_dir(&project).expect("project folder");
        fs::write(project.join(".env.oxidevault"), "API_TOKEN={{api_token}}\n").expect("synthetic template");
        access_flow::add_project(&project, None, cx);
        access_flow::bind("api_token", ENTRY, "Password", cx);
        Self {
            temp,
            _guard: guard,
            profile,
            project,
            bearer,
            app,
            session,
            cx,
        }
    }

    /// A new authenticated connection of the paired terminal.
    fn peer(&mut self) -> Peer {
        let peer = Peer::open(&self.profile.join("ipc"));
        let login = peer.exchange(
            Operation::Authenticate {
                role: Role::Terminal,
                bearer: Bearer::new(self.bearer.expose().to_owned()).expect("bearer"),
                build: "synthetic-build".into(),
            },
            self.cx,
        );
        assert!(matches!(login, Outcome::Success(ResultBody::Session { .. })));
        peer
    }

    fn run(&self, argument: &str) -> Operation {
        Operation::Launch {
            masking: oxidevault_access::protocol::Masking::Off,
            project: self.project.to_str().expect("test path").into(),
            environment: None,
            executable: "/bin/echo".into(),
            argv: vec![argument.into()],
        }
    }

    /// Ask, then answer the card with the desktop's own timed approval.
    fn grant(&mut self, argument: &str, keep: bool) {
        let peer = self.peer();
        peer.send(self.run(argument));
        access_ui::wait_for("access-allow", self.cx);
        self.cx.background_executor.advance_clock(Duration::from_millis(700));
        self.app
            .update(self.cx, |app, cx| app.access_approve_for(900, keep, cx))
            .expect("allow for a time");
        let Outcome::Success(ResultBody::Released { release, .. }) = peer.next(self.cx) else {
            panic!("the approved request was not released");
        };
        assert!(matches!(
            release,
            Release::Granted {
                used: 1,
                use_limit: 100,
                ..
            }
        ));
    }

    /// The use number and the digest of the released value, or the refusal.
    fn ask(&mut self, argument: &str) -> Result<(u32, [u8; 32]), Code> {
        let peer = self.peer();
        match peer.exchange(self.run(argument), self.cx) {
            Outcome::Success(ResultBody::Released {
                pairing_use: oxidevault_access::protocol::PairingUse::Person,
                env,
                release: Release::Granted { used, .. },
            }) => {
                let value = digest(env["API_TOKEN"].expose());
                let ack = peer.exchange(Operation::LaunchAck { request: "r1".into() }, self.cx);
                assert!(matches!(ack, Outcome::Success(ResultBody::Authenticated)));
                Ok((used, value))
            }
            Outcome::Failure(code) => Err(code),
            Outcome::Success(_) => panic!("unexpected answer"),
        }
    }

    fn journal(&self) -> String {
        fs::read_to_string(self.profile.join("policy.log")).expect("journal")
    }

    /// No file below the access directory holds a field value or an approved argument.
    fn assert_files_hold_no_grant_state(&self) {
        let mut pending = vec![self.profile.clone()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(&dir).expect("list").map(|e| e.expect("entry")) {
                let kind = entry.file_type().expect("type");
                if kind.is_dir() {
                    pending.push(entry.path());
                } else if kind.is_file() {
                    let bytes = fs::read(entry.path()).expect("read");
                    for marker in VALUES
                        .iter()
                        .chain(&[KEPT, PLAIN, "\"argv\"", "\"expires_at\"", "\"holder\""])
                    {
                        assert!(
                            !bytes.windows(marker.len()).any(|w| w == marker.as_bytes()),
                            "grant state reached a file"
                        );
                    }
                }
            }
        }
    }
}

#[gpui::test]
fn a_lock_removes_the_vault_session_and_leaves_only_the_marked_grant_serving(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.grant(KEPT, true);
    rig.grant(PLAIN, false);
    assert_eq!(rig.ask(KEPT), Ok((2, digest(VALUES[1]))));
    assert_eq!(rig.ask(PLAIN).map(|(used, _)| used), Ok(2));
    // Only the marked grant's own bound value is held apart from the vault.
    let (held, unlocked) = rig.app.read_with(rig.cx, |app, _| app.access_secret_inventory());
    assert!(unlocked);
    assert_eq!(held, [digest(VALUES[1])]);

    // A grant does not defer the lock: the session is gone at once.
    rig.session.update(rig.cx, Session::lock);
    rig.cx.run_until_parked();
    let (held, unlocked) = rig.app.read_with(rig.cx, |app, _| app.access_secret_inventory());
    assert!(
        !unlocked
            && rig
                .app
                .read_with(rig.cx, |app, _| app.session().is_none() && app.unlock_view().is_some())
    );
    rig.session.read_with(rig.cx, |session, _| {
        assert!(
            session.detail.is_none(),
            "no decrypted entry is left in the old session"
        );
    });
    // After the lock the only field value the desktop keeps is that one. The user name,
    // which no grant covers, is not among them.
    assert_eq!(held, [digest(VALUES[1])]);
    assert!(!held.contains(&digest(VALUES[0])));
    assert_eq!(
        rig.app.update(rig.cx, |app, _| app.access_grants()),
        [(1, 2, 100, true)]
    );
    assert!(
        rig.journal()
            .lines()
            .last()
            .expect("state")
            .contains("\"reason\":\"locked\"")
    );
    assert!(rig.app.read_with(rig.cx, |app, _| app.access_serving_locked()));

    // The exact plan is served from the holder. Everything else is answered `locked`.
    assert_eq!(rig.ask(KEPT), Ok((3, digest(VALUES[1]))));
    assert_eq!(rig.ask(PLAIN), Err(Code::Locked));
    assert_eq!(rig.ask("synthetic-other-argument"), Err(Code::Locked));
    let peer = rig.peer();
    let check = Operation::CheckBindings {
        project: rig.project.to_str().expect("test path").into(),
        environment: None,
    };
    assert!(matches!(peer.exchange(check, rig.cx), Outcome::Failure(Code::Locked)));
    assert!(matches!(
        peer.exchange(Operation::ListProjects {}, rig.cx),
        Outcome::Failure(Code::Locked)
    ));
    let stranger = Peer::open(&rig.profile.join("ipc"));
    let begin = Operation::PairBegin {
        pairing_use: None,
        role: Role::Terminal,
        label: None,
    };
    assert!(matches!(
        stranger.exchange(begin, rig.cx),
        Outcome::Failure(Code::Locked)
    ));
    rig.assert_files_hold_no_grant_state();

    // Stop needs no password. The holder is wiped and the endpoint closes with it.
    assert_eq!(rig.app.update(rig.cx, |app, _| app.access_stop_grants()), 1);
    let (held, _) = rig.app.read_with(rig.cx, |app, _| app.access_secret_inventory());
    assert!(held.is_empty());
    assert!(!rig.app.read_with(rig.cx, |app, _| app.access_serving_locked()));
    assert!(
        transport::connect(&rig.profile.join("ipc")).is_err(),
        "the endpoint is closed"
    );
    assert!(
        rig.journal()
            .lines()
            .last()
            .expect("state")
            .contains("\"reason\":\"stopped\"")
    );
    rig.assert_files_hold_no_grant_state();
    // What ran while locked is reported once: the command and the count.
    let report = rig.app.update(rig.cx, |app, _| app.access_unlock_report());
    assert_eq!(report, [("/bin/echo".to_owned(), vec![KEPT.to_owned()], 1)]);
    assert!(rig.app.update(rig.cx, |app, _| app.access_unlock_report()).is_empty());
    drop(rig.temp);
}

#[gpui::test]
fn the_idle_lock_runs_on_its_timer_with_grants_present_and_ends_the_unmarked_one(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.grant(KEPT, true);
    rig.grant(PLAIN, false);
    // No input reaches the desktop. Requests from the client are not activity.
    let mut waited = Duration::ZERO;
    while rig.app.read_with(rig.cx, |app, _| app.session().is_some()) {
        assert!(waited < Duration::from_secs(3 * 3600), "the idle lock never ran");
        // The idle clock advances virtually. The per-pair refresh limit uses real time.
        let peer = rig.peer();
        match peer.exchange(Operation::ClientOverview {}, rig.cx) {
            Outcome::Success(ResultBody::Overview { .. }) => {}
            Outcome::Failure(Code::Busy) if !waited.is_zero() => {}
            _ => panic!("expected overview or refresh limit"),
        }
        rig.cx.background_executor.advance_clock(Duration::from_secs(10));
        rig.cx.run_until_parked();
        waited += Duration::from_secs(10);
    }
    let state = rig.journal().lines().last().expect("state").to_owned();
    assert!(
        state.contains("\"reason\":\"idle_suspended\""),
        "the unmarked grant ended"
    );
    let (held, unlocked) = rig.app.read_with(rig.cx, |app, _| app.access_secret_inventory());
    assert!(!unlocked);
    assert_eq!(held, [digest(VALUES[1])]);
    assert_eq!(rig.ask(KEPT), Ok((2, digest(VALUES[1]))));
    assert_eq!(rig.ask(PLAIN), Err(Code::Locked));
    // The marked grant ends at its own limit, and the endpoint closes after it.
    assert_eq!(rig.app.update(rig.cx, |app, _| app.access_stop_grants()), 1);
    assert!(transport::connect(&rig.profile.join("ipc")).is_err());
    drop(rig.temp);
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// A vault with an unsaved change is covered instead of locked. Requests get what idle suspension
/// gives them: the marked grant is served, everything else is refused, and no card opens. The
/// right master key does not turn local access back on.
#[gpui::test]
fn a_covered_vault_serves_only_the_marked_grant_until_local_access_is_resumed(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.grant(KEPT, true);
    rig.grant(PLAIN, false);
    rig.session.update(rig.cx, |s, cx| {
        let parent = s.tree.as_ref().expect("group tree").id;
        let name = "Synthetic unsaved group".into();
        s.execute(VaultCommand::CreateGroup { parent, name }, cx)
            .expect("unsaved edit");
    });
    // The compare after the edit finds both grants unchanged.
    pump(rig.cx);
    rig.cx.background_executor.advance_clock(Duration::from_secs(300));
    access_ui::draw(rig.cx);
    let refuse_all_but_the_marked_grant = |rig: &mut Rig<'_>, uses: u32| {
        assert_eq!(rig.ask(KEPT), Ok((uses, digest(VALUES[1]))));
        assert_eq!(rig.ask(PLAIN), Err(Code::Suspended));
        assert_eq!(rig.ask("synthetic-other-argument"), Err(Code::Suspended));
        let peer = rig.peer();
        let check = Operation::CheckBindings {
            project: rig.project.to_str().expect("test path").into(),
            environment: None,
        };
        assert!(matches!(
            peer.exchange(check, rig.cx),
            Outcome::Failure(Code::Suspended)
        ));
        assert_eq!(rig.app.read_with(rig.cx, OxideVault::access_pending_approvals), 0);
        assert!(rig.cx.debug_bounds("access-pending").is_none());
    };
    let covered = |rig: &mut Rig<'_>| rig.app.read_with(rig.cx, |app, _| app.cover_view().is_some());
    assert!(covered(&mut rig) && rig.cx.debug_bounds("cover").is_some());
    assert!(matches!(
        rig.peer().exchange(Operation::ClientOverview {}, rig.cx),
        Outcome::Failure(Code::Locked)
    ));
    refuse_all_but_the_marked_grant(&mut rig, 2);
    assert!(
        rig.journal()
            .lines()
            .last()
            .expect("state")
            .contains("\"reason\":\"idle_suspended\"")
    );
    // A wrong answer takes the vault to a background thread and back. No grant ends for it.
    rig.cx.simulate_input("synthetic-wrong");
    rig.cx.simulate_keystrokes("enter");
    pump(rig.cx);
    assert!(covered(&mut rig));
    refuse_all_but_the_marked_grant(&mut rig, 3);
    assert!(
        rig.cx.debug_bounds("lock-stop-all").is_some(),
        "the cover offers Stop all while a grant keeps working"
    );

    rig.cx.background_executor.advance_clock(Duration::from_secs(1));
    access_ui::draw(rig.cx);
    rig.cx.simulate_input("ov-fixture-password");
    rig.cx.simulate_keystrokes("enter");
    access_ui::draw(rig.cx);
    assert!(!covered(&mut rig));
    refuse_all_but_the_marked_grant(&mut rig, 4);
    access_ui::click("access-resume", rig.cx);
    assert!(rig.session.read_with(rig.cx, |session, _| session.is_dirty()));
    drop(rig.temp);
}

/// Frames that ask for what only the desktop's own action may do: a lifetime, a marker, a
/// created, listed or extended grant. Each is refused where it is read, so the connection
/// ends with no answer.
fn send_forged_grant_frames(rig: &mut Rig) {
    let project = rig.project.to_str().expect("test path").to_owned();
    let frames = [
        format!(
            r#"{{"v":4,"id":"g1","op":"launch","project":"{project}","executable":"/bin/echo","argv":["{PLAIN}"],"lifetime":900}}"#
        ),
        format!(
            r#"{{"v":4,"id":"g2","op":"launch","project":"{project}","executable":"/bin/echo","argv":["{KEPT}"],"after_lock":true}}"#
        ),
        r#"{"v":4,"id":"g3","op":"grant_create","lifetime_secs":900}"#.to_owned(),
        r#"{"v":4,"id":"g4","op":"list_grants"}"#.to_owned(),
        r#"{"v":4,"id":"g5","op":"grant_extend","grant":"grant-1"}"#.to_owned(),
    ];
    for frame in frames {
        let mut stream = transport::connect(&rig.profile.join("ipc")).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_millis(20)))
            .expect("timeout");
        let length = u32::try_from(frame.len()).expect("short frame").to_le_bytes();
        stream.write_all(&length).expect("prefix");
        stream.write_all(frame.as_bytes()).expect("frame");
        // The frame is refused where it is read: the connection ends with no answer.
        let end = Instant::now() + Duration::from_secs(10);
        let mut reply = [0_u8; 1];
        loop {
            match stream.read(&mut reply) {
                Ok(0) => break,
                Ok(_) => panic!("a grant frame was answered"),
                Err(_) => assert!(Instant::now() < end, "the connection stayed open"),
            }
            pump(rig.cx);
        }
    }
}

#[gpui::test]
fn no_frame_from_a_client_creates_extends_lists_or_marks_a_grant(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.grant(KEPT, false);
    let before = rig.app.update(rig.cx, |app, _| app.access_grants());
    send_forged_grant_frames(&mut rig);
    assert_eq!(rig.app.update(rig.cx, |app, _| app.access_grants()), before);
    assert_eq!(rig.app.read_with(rig.cx, OxideVault::access_pending_approvals), 0);
    // The grant is unchanged: its plan is still covered, as use 2.
    assert_eq!(rig.ask(KEPT).map(|(used, _)| used), Ok(2));
    drop(rig.temp);
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// The same frames while the vault is locked, when only a grant marked to keep
/// working is served. None creates a grant, extends one, lists one or marks one: the grants,
/// the held values and the journal are as they were, no card is waiting, and the grant
/// that existed still serves exactly its own plan and nothing else.
#[gpui::test]
fn no_frame_from_a_client_creates_extends_lists_or_marks_a_grant_while_locked(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.grant(KEPT, true);
    rig.session.update(rig.cx, Session::lock);
    rig.cx.run_until_parked();
    assert!(rig.app.read_with(rig.cx, |app, _| app.access_serving_locked()));
    let grants = rig.app.update(rig.cx, |app, _| app.access_grants());
    let (held, unlocked) = rig.app.read_with(rig.cx, |app, _| app.access_secret_inventory());
    assert!(!unlocked && grants == [(1, 1, 100, true)] && held == [digest(VALUES[1])]);
    let journal = rig.journal();

    send_forged_grant_frames(&mut rig);

    assert_eq!(rig.app.update(rig.cx, |app, _| app.access_grants()), grants);
    assert_eq!(
        rig.app.read_with(rig.cx, |app, _| app.access_secret_inventory()),
        (held, false)
    );
    assert_eq!(rig.app.read_with(rig.cx, OxideVault::access_pending_approvals), 0);
    assert_eq!(rig.journal(), journal, "no frame wrote a record");
    assert!(rig.app.read_with(rig.cx, |app, _| app.access_serving_locked()));
    // The grant that existed serves its own plan only. A plan with a marker or a lifetime
    // in its frame was never read as a request.
    assert_eq!(rig.ask(KEPT), Ok((2, digest(VALUES[1]))));
    assert_eq!(rig.ask(PLAIN), Err(Code::Locked));
    rig.assert_files_hold_no_grant_state();
    drop(rig.temp);
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// **Stop all** on the cover needs no password, ends the marked grant and leaves the vault hidden.
#[gpui::test]
fn stop_all_on_the_cover_ends_the_marked_grant(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.grant(KEPT, true);
    rig.session.update(rig.cx, |s, cx| {
        let parent = s.tree.as_ref().expect("group tree").id;
        let name = "Synthetic unsaved group".into();
        s.execute(VaultCommand::CreateGroup { parent, name }, cx)
            .expect("unsaved edit");
    });
    pump(rig.cx);
    rig.cx.background_executor.advance_clock(Duration::from_secs(300));
    access_ui::draw(rig.cx);
    assert_eq!(rig.ask(KEPT), Ok((2, digest(VALUES[1]))));
    access_ui::click("lock-stop-all", rig.cx);
    assert!(rig.app.read_with(rig.cx, |app, _| app.cover_view().is_some()));
    assert_eq!(rig.ask(KEPT), Err(Code::Suspended));
    assert!(rig.cx.debug_bounds("lock-stop-all").is_none());
    drop(rig.temp);
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// A save suspends local access until **Resume** and ends no approval. When the idle time passes
/// in that state, an approval that is not marked to keep working ends all the same. The marked one
/// stays but is refused, so the cover does not say that it works.
#[gpui::test]
fn the_idle_time_ends_the_unmarked_grant_also_after_a_save(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.grant(KEPT, true);
    rig.grant(PLAIN, false);
    let add_group = |rig: &mut Rig<'_>, name: &str| {
        rig.session.update(rig.cx, |s, cx| {
            let parent = s.tree.as_ref().expect("group tree").id;
            let name = name.into();
            s.execute(VaultCommand::CreateGroup { parent, name }, cx).expect("edit");
        });
    };
    add_group(&mut rig, "Synthetic saved group");
    rig.session.update(rig.cx, Session::save);
    pump(rig.cx);
    assert!(!rig.session.read_with(rig.cx, |s, _| s.is_dirty() || s.is_saving()));
    add_group(&mut rig, "Synthetic unsaved group");
    pump(rig.cx);
    for argument in [KEPT, PLAIN] {
        assert_eq!(rig.ask(argument), Err(Code::Suspended), "the save suspended it");
    }
    let active = |rig: &mut Rig<'_>| -> Vec<bool> {
        let grants = rig.app.update(rig.cx, |app, _| app.access_grants());
        grants.iter().map(|(_, _, _, held)| *held).collect()
    };
    assert_eq!(active(&mut rig), [true, false], "and ended neither");

    rig.cx.background_executor.advance_clock(Duration::from_secs(300));
    access_ui::draw(rig.cx);
    assert!(rig.app.read_with(rig.cx, |app, _| app.cover_view().is_some()));
    assert_eq!(active(&mut rig), [true], "only the marked one is left");
    assert!(
        rig.journal()
            .lines()
            .last()
            .expect("state")
            .contains("\"reason\":\"idle_suspended\"")
    );
    assert_eq!(rig.ask(KEPT), Err(Code::Suspended));
    access_ui::draw(rig.cx);
    assert!(
        rig.cx.debug_bounds("lock-grants").is_none(),
        "the cover does not say that a refused approval works"
    );

    rig.cx.simulate_input("ov-fixture-password");
    rig.cx.simulate_keystrokes("enter");
    access_ui::draw(rig.cx);
    assert!(rig.app.read_with(rig.cx, |app, _| app.cover_view().is_none()));
    access_ui::click("access-resume", rig.cx);
    assert_eq!(rig.ask(KEPT), Ok((2, digest(VALUES[1]))));
    // The other command asks again.
    let peer = rig.peer();
    peer.send(rig.run(PLAIN));
    access_ui::wait_for("access-allow", rig.cx);
    assert_eq!(rig.app.read_with(rig.cx, OxideVault::access_pending_approvals), 1);
    drop(rig.temp);
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// The folder picker of the local access screen was open before the idle time. A folder chosen
/// under the cover does not wait for **Add** after the right answer.
#[gpui::test]
fn a_folder_chosen_under_the_cover_is_dropped(cx: &mut TestAppContext) {
    let rig = Rig::new(cx);
    rig.session.update(rig.cx, |s, cx| {
        let parent = s.tree.as_ref().expect("group tree").id;
        let name = "Synthetic unsaved group".into();
        s.execute(VaultCommand::CreateGroup { parent, name }, cx)
            .expect("unsaved edit");
    });
    // From the open project back to the list, which has the control.
    access_ui::click("project-back", rig.cx);
    access_ui::click("access-add-project", rig.cx);
    rig.cx.background_executor.advance_clock(Duration::from_secs(300));
    access_ui::draw(rig.cx);
    assert!(rig.app.read_with(rig.cx, |app, _| app.cover_view().is_some()));
    let folder = rig.temp.path().join("other");
    fs::create_dir(&folder).expect("folder");
    let chosen = folder.clone();
    rig.cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    access_ui::draw(rig.cx);
    rig.cx.simulate_input("ov-fixture-password");
    rig.cx.simulate_keystrokes("enter");
    access_ui::draw(rig.cx);
    assert!(rig.app.read_with(rig.cx, |app, _| app.cover_view().is_none()));
    assert!(!access_flow::shown("access-add-card", rig.cx));
    access_ui::click("access-resume", rig.cx);
    // The same steps work without the cover in between.
    access_flow::pick_folders(&[&folder], None, rig.cx);
    assert!(access_flow::shown("access-add-card", rig.cx));
    drop(rig.temp);
}
