//! Many projects in one desktop session: five folders, five labelled clients, one vault.
//!
//! Every test runs the real desktop window, the real local transport and a disposable
//! vault. The clients are paired with the real terminal client under `OXIDEVAULT_CLIENT`,
//! so each has its own token file. Values are compared by digest and never printed.
//!
//! @see docs/specs/320-approvals/spec.md [FR-5]
//! @see docs/specs/320-approvals/design.md [DES-LIMIT]
//! @see docs/specs/310-project-bindings/spec.md [FR-3]
//! @see docs/specs/310-project-bindings/design.md [DES-BIND]
#![cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]

use std::fs;
use std::io::{self, BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext, VisualTestContext};
use oxidevault_access::credential;
use oxidevault_access::protocol::{
    self, Bearer, BindingState, Code, Operation, Outcome, ProjectState, Release, Request, ResultBody, Role,
};
use oxidevault_access::transport;
use oxidevault_app::app::OxideVault;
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
use access_ui::{click, draw, wait_for};

/// The preferences override is one per process, so the tests here take turns.
static PREFS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Project folders, and the clients that work in them.
const PROJECTS: usize = 5;
/// Requests the desktop holds at once.
const SLOTS: usize = 8;
const STAGING: &str = "staging";
/// The alias every template declares. Each project binds it to a different entry.
const SHARED: &str = "api_token";

fn title(entry: usize) -> String {
    format!("Synthetic entry {entry:02}")
}

/// The user name of an entry. Bound to the alias only its own project declares.
fn login(entry: usize) -> String {
    format!("ov-synthetic-login-{entry:02}-q3")
}

/// The password of an entry. Bound to the shared alias name.
fn secret(entry: usize) -> String {
    format!("ov-synthetic-secret-{entry:02}-k7")
}

fn digest(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

fn hex(text: &str) -> String {
    digest(text).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn label(client: usize) -> String {
    format!("session-{client}")
}

/// One project folder with one of its environments.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Scope {
    project: usize,
    folder: PathBuf,
    environment: Option<&'static str>,
}

impl Scope {
    /// The entry this scope alone is bound to.
    fn entry(&self) -> usize {
        self.project + if self.environment.is_some() { PROJECTS } else { 0 }
    }

    /// The alias only this scope declares.
    fn own(&self) -> String {
        match self.environment {
            Some(name) => format!("own_{}_{name}", self.project),
            None => format!("own_{}", self.project),
        }
    }

    fn file(&self) -> PathBuf {
        self.folder.join(match self.environment {
            Some(name) => format!(".env.oxidevault.{name}"),
            None => ".env.oxidevault".to_owned(),
        })
    }

    fn template(&self) -> String {
        format!("API_TOKEN={{{{{SHARED}}}}}\nOWN={{{{{}}}}}\n", self.own())
    }

    fn path(&self) -> String {
        self.folder.to_str().expect("test path").to_owned()
    }

    fn launch(&self, argument: &str) -> Operation {
        Operation::Launch {
            masking: oxidevault_access::protocol::Masking::Off,
            project: self.path(),
            environment: self.environment.map(str::to_owned),
            executable: "/bin/echo".into(),
            argv: vec![argument.into()],
        }
    }
}

/// One connection of a client. Requests are numbered `r0`, `r1`, … in the order sent.
struct Peer {
    requests: mpsc::Sender<Operation>,
    replies: mpsc::Receiver<io::Result<Outcome>>,
}

impl Peer {
    fn open(ipc: &Path) -> Self {
        let mut stream = transport::connect(ipc).expect("connect real local transport");
        stream
            .set_read_timeout(Some(Duration::from_secs(40)))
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

    /// The answer, if one has arrived.
    fn arrived(&self) -> Option<Outcome> {
        match self.replies.try_recv() {
            Ok(result) => Some(result.expect("desktop reply")),
            Err(mpsc::TryRecvError::Disconnected) => panic!("worker exited before replying"),
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }

    fn next(&self, cx: &mut VisualTestContext) -> Outcome {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(outcome) = self.arrived() {
                return outcome;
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

/// Let the desktop serve what arrived. Its clock moves a little faster than the wall clock,
/// so a request that waits for a subprocess stays inside its 60 seconds.
fn pump(cx: &mut VisualTestContext) {
    cx.background_executor.advance_clock(Duration::from_millis(25));
    draw(cx);
    thread::sleep(Duration::from_millis(5));
}

/// What a client received for a run: the digest of each key's value, or the refusal.
type Answer = Result<Vec<(String, [u8; 32])>, Code>;

fn answer(outcome: Outcome) -> Answer {
    match outcome {
        Outcome::Success(ResultBody::Released { env, .. }) => Ok(env
            .iter()
            .map(|(key, value)| (key.clone(), digest(value.expose())))
            .collect()),
        Outcome::Failure(code) => Err(code),
        Outcome::Success(_) => panic!("unexpected answer to a run"),
    }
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
        for entry in 0..2 * PROJECTS {
            for value in [login(entry), secret(entry)] {
                assert!(
                    !self.stderr.contains(&value) && self.stdout.iter().all(|line| !line.contains(&value)),
                    "a field value reached a terminal stream"
                );
            }
        }
    }
}

impl Running {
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

    fn running(&mut self) -> bool {
        self.child.try_wait().expect("poll the terminal client").is_none()
    }

    /// Wait for the next stdout line while the desktop keeps serving.
    fn line(&mut self, cx: &mut VisualTestContext) -> String {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if let Ok(line) = self.lines.try_recv() {
                self.seen.push(line.clone());
                return line;
            }
            assert!(self.running(), "the terminal client ended early");
            pump(cx);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        panic!("no further stdout line");
    }

    fn finish(mut self, cx: &mut VisualTestContext) -> Ended {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if !self.running() {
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
        panic!("the terminal client did not finish");
    }
}

struct Rig<'a> {
    temp: tempfile::TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
    profile: PathBuf,
    cli: PathBuf,
    /// The default environment of each project, then the staging one of each when asked for.
    scopes: Vec<Scope>,
    app: Entity<OxideVault>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Rig<'a> {
    /// An unlocked synthetic vault with local access on, `clients` terminals paired under
    /// their own labels, and five projects. Each project binds the shared alias name to
    /// its own entry's password and an alias of its own to that entry's user name.
    fn new(clients: usize, staging: bool, cx: &'a mut TestAppContext) -> Self {
        let guard = PREFS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let temp = tempfile::Builder::new()
            .prefix("ov-many-")
            .tempdir_in("/private/tmp")
            .expect("short private temporary directory");
        let root = temp.path().canonicalize().expect("canonical temporary directory");
        let (profile, vault) = (root.join("profile"), root.join("vault.kdbx"));
        let mut service = VaultService::create(
            &vault,
            Credentials::password("ov-fixture-password".to_owned().into()),
            "Many projects sample",
        )
        .expect("create synthetic vault");
        let VaultOutcome::Tree(tree) = service.execute(VaultCommand::Tree).expect("root group") else {
            panic!("missing root group");
        };
        for entry in 0..2 * PROJECTS {
            service
                .execute(VaultCommand::CreateEntry {
                    group: tree.id,
                    edit: EntryEdit {
                        title: title(entry),
                        username: login(entry),
                        password: secret(entry).into(),
                        ..Default::default()
                    },
                })
                .expect("add synthetic entry");
        }
        service.execute(VaultCommand::Save).expect("save synthetic vault");
        drop(service);
        prefs::set_file_override(root.join("prefs.conf"));
        let cli = cli::cli_binary(&root);
        let (app, cx) = access_ui::open(vault, profile.clone(), cx);
        cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(2400.)));
        cx.dispatch_action(actions::LocalAccess);
        click("access-enable", cx);
        let mut rig = Self {
            temp,
            _guard: guard,
            profile,
            cli,
            scopes: Vec::new(),
            app,
            cx,
        };
        for client in 0..clients {
            rig.pair(client);
        }
        click("access-tab-projects", rig.cx);
        let environments: &[Option<&'static str>] = if staging { &[None, Some(STAGING)] } else { &[None] };
        for &environment in environments {
            for project in 0..PROJECTS {
                let scope = Scope {
                    project,
                    folder: root.join(format!("project-{project}")),
                    environment,
                };
                if environment.is_none() {
                    fs::create_dir(&scope.folder).expect("project folder");
                }
                fs::write(scope.file(), scope.template()).expect("synthetic template");
                add_project(&scope.folder, environment, rig.cx);
                bind(SHARED, &title(scope.entry()), "Password", rig.cx);
                bind(&scope.own(), &title(scope.entry()), "UserName", rig.cx);
                click("project-back", rig.cx);
                rig.scopes.push(scope);
            }
        }
        rig
    }

    /// Pair one labelled client with the real `pair` command and the screen's controls.
    fn pair(&mut self, client: usize) {
        let mut command = cli::pairing_cli(&self.cli, &self.profile);
        command
            .env("OXIDEVAULT_CLIENT", label(client))
            .current_dir(self.temp.path())
            .stdin(Stdio::piped());
        let cx = &mut *self.cx;
        // The pairing controls are in the guide until the first pair, then on the Clients tab.
        if !shown("access-pair-terminal", cx) {
            click("access-tab-clients", cx);
        }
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
        assert_eq!(pairing.finish(cx).code, Some(0), "client {client} paired");
    }

    /// The folder that holds one client's token file.
    fn token_folder(&self, client: usize) -> PathBuf {
        self.profile.join("clients").join(label(client))
    }

    /// A new connection, and the answer to presenting the client's own token file.
    fn login(&mut self, client: usize) -> (Peer, Outcome) {
        let bearer = credential::load(&self.token_folder(client)).expect("the client's own token file");
        let peer = Peer::open(&self.profile.join("ipc"));
        let login = peer.exchange(
            Operation::Authenticate {
                role: Role::Terminal,
                bearer: Bearer::new(bearer.expose().to_owned()).expect("bearer"),
                build: "synthetic-build".into(),
            },
            self.cx,
        );
        (peer, login)
    }

    /// A new authenticated connection of one client.
    fn peer(&mut self, client: usize) -> Peer {
        let (peer, login) = self.login(client);
        assert!(
            matches!(login, Outcome::Success(ResultBody::Session { .. })),
            "client {client} authenticates"
        );
        peer
    }

    fn pending(&self) -> usize {
        self.app.read_with(self.cx, OxideVault::access_pending_approvals)
    }

    /// Wait until the desktop holds this many requests.
    fn wait_pending(&mut self, count: usize) {
        let end = Instant::now() + Duration::from_secs(20);
        while self.pending() != count {
            assert!(Instant::now() < end, "the desktop never held {count} requests");
            pump(self.cx);
        }
    }

    /// The scope of the request whose card is shown.
    fn shown_scope(&mut self) -> Option<(PathBuf, Option<String>)> {
        wait_for("access-deny", self.cx);
        self.app.update(self.cx, OxideVault::access_pending_project)
    }

    fn assert_shows(&mut self, scope: &Scope) {
        assert_eq!(
            self.shown_scope(),
            Some((scope.folder.clone(), scope.environment.map(str::to_owned))),
            "the card is for project {} in arrival order",
            scope.project
        );
    }

    /// Acknowledge a release on the connection that asked. The run was request `r1`.
    fn acknowledge(&mut self, peer: &Peer) {
        let ack = peer.exchange(Operation::LaunchAck { request: "r1".into() }, self.cx);
        assert!(matches!(ack, Outcome::Success(ResultBody::Authenticated)));
    }

    /// Ask as one client and answer the card with **Allow once**, or return the refusal
    /// when the desktop answers without a card.
    fn ask(&mut self, client: usize, scope: &Scope, argument: &str) -> Answer {
        // Inside the 30 requests a minute that one client may make.
        self.cx.background_executor.advance_clock(Duration::from_millis(2_100));
        let peer = self.peer(client);
        peer.send(scope.launch(argument));
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(outcome) = peer.arrived() {
                assert_eq!(self.pending(), 0);
                return answer(outcome);
            }
            if self.pending() == 1 {
                break;
            }
            assert!(Instant::now() < end, "neither a card nor an answer");
            pump(self.cx);
        }
        self.assert_shows(scope);
        click("access-allow", self.cx);
        let released = answer(peer.next(self.cx));
        if released.is_ok() {
            self.acknowledge(&peer);
        }
        released
    }

    /// What this scope's own bindings release: the shared alias and its own alias.
    fn own_values(scope: &Scope) -> Vec<(String, [u8; 32])> {
        vec![
            ("API_TOKEN".to_owned(), digest(&secret(scope.entry()))),
            ("OWN".to_owned(), digest(&login(scope.entry()))),
        ]
    }

    fn terminal(&self, client: usize, folder: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(&self.cli);
        command
            .current_dir(folder)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("OXIDEVAULT_ACCESS_DIR", &self.profile)
            .env("OXIDEVAULT_CLIENT", label(client))
            .stdin(Stdio::null())
            .args(args);
        command
    }

    /// Start `run` in a project folder. The child compares each value it received with a
    /// digest, writes only `ok` to the sentinel and exits with 29.
    fn run(&self, client: usize, scope: &Scope, sentinel: &str) -> Running {
        fs::write(
            scope.folder.join("verify.py"),
            "import hashlib, os, pathlib, sys\n\
             for pair in sys.argv[2:]:\n\
             \x20   key, want = pair.split(':')\n\
             \x20   assert hashlib.sha256(os.environ[key].encode()).hexdigest() == want\n\
             pathlib.Path(sys.argv[1]).write_text('ok')\n\
             sys.exit(29)\n",
        )
        .expect("write the synthetic child");
        let expected = [
            format!("API_TOKEN:{}", hex(&secret(scope.entry()))),
            format!("OWN:{}", hex(&login(scope.entry()))),
        ];
        let mut command = self.terminal(
            client,
            &scope.folder,
            &["run", "--", "/usr/bin/python3", "verify.py", sentinel],
        );
        command.args(expected);
        Running::start(&mut command)
    }

    fn journal(&self) -> String {
        fs::read_to_string(self.profile.join("policy.log")).expect("journal")
    }

    /// No field value is in the journal, which holds every history row.
    fn assert_history_holds_no_value(&self) {
        let journal = self.journal();
        for entry in 0..2 * PROJECTS {
            assert!(
                !journal.contains(&login(entry)) && !journal.contains(&secret(entry)),
                "a field value reached the history"
            );
        }
    }

    fn text(&mut self, selector: &str) -> Option<String> {
        draw(self.cx);
        self.app.read_with(self.cx, |app, cx| app.access_text(selector, cx))
    }

    /// Caller and scope of every row the activity list shows, newest first.
    fn activity(&mut self) -> Vec<(String, String)> {
        let mut rows = Vec::new();
        while let (Some(caller), Some(scope)) = (
            self.text(&format!("activity-caller-{}", rows.len())),
            self.text(&format!("activity-scope-{}", rows.len())),
        ) {
            rows.push((caller, scope));
        }
        rows
    }

    fn finish(self) {
        click("access-disable", self.cx);
        drop(self.temp);
    }
}

/// Criterion 1 on the socket: five clients in five projects wait at once, and each gets its
/// own decision.
#[gpui::test]
fn five_labelled_clients_each_hold_a_pending_request_and_are_answered_independently(cx: &mut TestAppContext) {
    let mut rig = Rig::new(PROJECTS, false, cx);
    let scopes = rig.scopes.clone();
    let mut peers = Vec::new();
    for (client, scope) in scopes.iter().enumerate() {
        let peer = rig.peer(client);
        peer.send(scope.launch("synthetic-argument"));
        rig.wait_pending(client + 1);
        peers.push(peer);
    }
    // All five wait. None was answered, so none was answered `busy`.
    assert_eq!(rig.pending(), PROJECTS);
    assert!(peers.iter().all(|peer| peer.arrived().is_none()));

    for (client, scope) in scopes.iter().enumerate() {
        rig.assert_shows(scope);
        let allow = client % 2 == 0;
        click(if allow { "access-allow" } else { "access-deny" }, rig.cx);
        let got = answer(peers[client].next(rig.cx));
        if allow {
            assert_eq!(
                got,
                Ok(Rig::own_values(scope)),
                "project {client} received its own values"
            );
            rig.acknowledge(&peers[client]);
        } else {
            assert_eq!(got, Err(Code::Denied));
        }
        // One decision answers one request: the rest still wait, unanswered.
        assert_eq!(rig.pending(), PROJECTS - client - 1);
        assert!(peers[client + 1..].iter().all(|peer| peer.arrived().is_none()));
    }
    rig.assert_history_holds_no_value();
    rig.finish();
}

/// Criterion 1 with the real terminal client: five sessions, each under its own
/// `OXIDEVAULT_CLIENT` and in its own folder, wait together.
#[gpui::test]
fn five_terminal_sessions_wait_together_and_each_receives_its_own_projects_values(cx: &mut TestAppContext) {
    let mut rig = Rig::new(PROJECTS, false, cx);
    let scopes = rig.scopes.clone();
    for client in 0..PROJECTS {
        assert!(
            rig.token_folder(client).join("terminal.pair").is_file(),
            "each session has its own token file"
        );
    }
    assert!(
        !rig.profile.join("terminal.pair").exists(),
        "no session used the default token file"
    );
    let mut sessions = Vec::new();
    for (client, scope) in scopes.iter().enumerate() {
        sessions.push(rig.run(client, scope, "ran"));
        rig.wait_pending(client + 1);
    }
    assert!(sessions.iter_mut().all(Running::running), "every session is waiting");
    for (client, scope) in scopes.iter().enumerate() {
        rig.assert_shows(scope);
        click(if client % 2 == 0 { "access-allow" } else { "access-deny" }, rig.cx);
        assert_eq!(rig.pending(), PROJECTS - client - 1);
    }
    for (client, (session, scope)) in sessions.into_iter().zip(&scopes).enumerate() {
        let ended = session.finish(rig.cx);
        ended.assert_no_value();
        assert!(!ended.stderr.contains("busy"), "session {client} was not answered busy");
        if client % 2 == 0 {
            // The child found the digests of this project's values, and of no other's.
            assert_eq!(ended.code, Some(29), "session {client}");
            assert_eq!(fs::read(scope.folder.join("ran")).expect("sentinel"), b"ok");
        } else {
            assert_eq!(ended.code, Some(4), "session {client}");
            assert!(ended.stderr.contains("oxidevault-cli: denied\n"));
            assert!(!scope.folder.join("ran").exists());
        }
    }
    rig.assert_history_holds_no_value();
    rig.finish();
}

/// Criterion 2: eight requests wait in arrival order, and a ninth is refused with words
/// that name the limit.
#[gpui::test]
fn the_sixth_to_eighth_request_queue_in_arrival_order_and_the_ninth_names_the_limit(cx: &mut TestAppContext) {
    let mut rig = Rig::new(SLOTS + 1, false, cx);
    let scopes = rig.scopes.clone();
    let scope = |client: usize| scopes[client % PROJECTS].clone();
    let mut peers = Vec::new();
    for client in 0..SLOTS {
        let peer = rig.peer(client);
        peer.send(scope(client).launch(&format!("synthetic-argument-{client}")));
        rig.wait_pending(client + 1);
        peers.push(peer);
    }
    assert!(
        peers.iter().all(|peer| peer.arrived().is_none()),
        "all eight wait, none refused"
    );

    // The ninth client has no request of its own waiting. It is refused for the limit.
    let ninth = rig.peer(SLOTS);
    assert_eq!(
        answer(ninth.exchange(scope(SLOTS).launch("synthetic-ninth"), rig.cx)),
        Err(Code::Busy)
    );
    let refused = Running::start(&mut rig.terminal(SLOTS, &scope(SLOTS).folder, &["run", "--", "/bin/echo", "ninth"]))
        .finish(rig.cx);
    assert_eq!(refused.code, Some(3));
    assert!(refused.stdout.is_empty(), "the refused command did not run");
    assert!(
        refused.stderr.ends_with(
            "oxidevault-cli: busy\nNext: answer a waiting request in OxideVault, then run this again. It holds one\n      \
             request per client and eight in total.\n"
        ),
        "{}",
        refused.stderr
    );
    refused.assert_no_value();
    assert_eq!(rig.pending(), SLOTS, "the refused requests took no slot");
    assert!(peers.iter().all(|peer| peer.arrived().is_none()));

    // Each card in turn answers the request that arrived next, and no other.
    for client in 0..SLOTS {
        rig.assert_shows(&scope(client));
        click("access-allow", rig.cx);
        let got = answer(peers[client].next(rig.cx));
        assert_eq!(got, Ok(Rig::own_values(&scope(client))), "request {client}");
        rig.acknowledge(&peers[client]);
        assert!(peers[client + 1..].iter().all(|peer| peer.arrived().is_none()));
        if client == 0 {
            // A slot is free again: the ninth client's request now waits, behind the others.
            ninth.send(scope(SLOTS).launch("synthetic-ninth"));
            rig.wait_pending(SLOTS);
        }
    }
    rig.assert_shows(&scope(SLOTS));
    click("access-deny", rig.cx);
    assert_eq!(answer(ninth.next(rig.cx)), Err(Code::Denied));
    rig.assert_history_holds_no_value();
    rig.finish();
}

// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]
/// One pairing holds at most four of the connections, and another client
/// still connects. A connection that ends gives its place back.
#[gpui::test]
fn one_client_cannot_hold_more_than_its_share_of_the_connections(cx: &mut TestAppContext) {
    let mut rig = Rig::new(2, false, cx);
    let mut held: Vec<Peer> = (0..4).map(|_| rig.peer(0)).collect();
    for _ in 0..3 {
        let (_refused, login) = rig.login(0);
        assert!(matches!(login, Outcome::Failure(Code::Busy)));
    }
    let other = rig.peer(1);
    let list = other.exchange(Operation::ListProjects {}, rig.cx);
    assert!(matches!(list, Outcome::Success(ResultBody::Projects { .. })));
    held.pop();
    let end = Instant::now() + Duration::from_secs(20);
    while !matches!(rig.login(0).1, Outcome::Success(ResultBody::Session { .. })) {
        assert!(Instant::now() < end, "the place never came back");
        pump(rig.cx);
    }
    drop(held);
    rig.finish();
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
/// Criterion 3: every ordered pair of the ten scopes, five folders with two environments
/// each. A request from scope A that uses what scope B declares never receives B's value.
#[gpui::test]
fn no_binding_crosses_a_folder_or_an_environment_for_any_pair_of_projects(cx: &mut TestAppContext) {
    let mut rig = Rig::new(1, true, cx);
    let scopes = rig.scopes.clone();
    assert_eq!(scopes.len(), 2 * PROJECTS);
    // Ten scopes are bound to ten entries, so each releases values no other scope has.
    let mut released = Vec::new();
    for scope in &scopes {
        let got = rig.ask(0, scope, "synthetic-own").expect("a scope's own request");
        assert_eq!(got, Rig::own_values(scope), "{scope:?}");
        released.push(got);
    }
    for (index, values) in released.iter().enumerate() {
        for other in &released[index + 1..] {
            assert!(
                values
                    .iter()
                    .all(|(_, value)| other.iter().all(|(_, theirs)| value != theirs))
            );
        }
    }

    let mut crossed = 0;
    for a in &scopes {
        for b in scopes.iter().filter(|b| *b != a) {
            let theirs = Rig::own_values(b);
            // Folder A now holds B's template. B's own alias is not bound in A, so nothing
            // is released and no card is shown.
            fs::write(a.file(), b.template()).expect("copy the other template");
            assert_eq!(
                rig.ask(0, a, "synthetic-cross"),
                Err(Code::MissingBinding),
                "{a:?} with the template of {b:?}"
            );
            let check = Operation::CheckBindings {
                project: a.path(),
                environment: a.environment.map(str::to_owned),
            };
            let Outcome::Success(ResultBody::Bindings { bindings }) = rig.peer(0).exchange(check, rig.cx) else {
                panic!("no binding states");
            };
            assert_eq!(bindings.get(&b.own()), Some(&BindingState::Missing));
            assert_eq!(bindings.get(SHARED), Some(&BindingState::Ready));

            // The alias name both declare resolves to A's binding, under whatever key asks.
            fs::write(a.file(), format!("FROM_OTHER={{{{{SHARED}}}}}\n")).expect("shared alias only");
            let got = rig
                .ask(0, a, "synthetic-cross")
                .expect("the shared alias is bound in A");
            assert_eq!(got, [("FROM_OTHER".to_owned(), digest(&secret(a.entry())))]);
            assert!(
                got.iter()
                    .all(|(_, value)| theirs.iter().all(|(_, other)| value != other)),
                "{a:?} received a value of {b:?}"
            );
            fs::write(a.file(), a.template()).expect("restore the template");
            crossed += 1;
        }
    }
    assert_eq!(crossed, 2 * PROJECTS * (2 * PROJECTS - 1));

    // A folder the desktop was never given holds a copy of a project's template. A request
    // from it is refused: the project's bindings belong to the project's folder.
    let stray = Scope {
        project: 0,
        folder: rig.temp.path().canonicalize().expect("root").join("stray"),
        environment: None,
    };
    fs::create_dir(&stray.folder).expect("stray folder");
    fs::write(stray.file(), scopes[0].template()).expect("copied template");
    assert!(rig.ask(0, &stray, "synthetic-stray").is_err());
    // An environment the folder was never given is refused the same way.
    let unknown = Scope {
        environment: Some("preview"),
        ..scopes[0].clone()
    };
    fs::write(unknown.file(), scopes[0].template()).expect("copied template");
    assert!(rig.ask(0, &unknown, "synthetic-unknown").is_err());
    rig.assert_history_holds_no_value();
    rig.finish();
}

/// Grants are per plan: a timed approval of one project's command covers neither the same
/// command in another project nor another client.
#[gpui::test]
fn a_grant_for_one_projects_command_never_covers_another_project(cx: &mut TestAppContext) {
    let mut rig = Rig::new(2, false, cx);
    let scopes = rig.scopes.clone();
    let peer = rig.peer(0);
    peer.send(scopes[0].launch("synthetic-granted"));
    rig.assert_shows(&scopes[0]);
    rig.cx.background_executor.advance_clock(Duration::from_millis(700));
    rig.app
        .update(rig.cx, |app, cx| app.access_approve_for(900, false, cx))
        .expect("allow for a time");
    assert!(matches!(
        peer.next(rig.cx),
        Outcome::Success(ResultBody::Released {
            release: Release::Granted { used: 1, .. },
            ..
        })
    ));
    rig.acknowledge(&peer);

    // The same client, project, program and argument: covered, with no card.
    let again = rig.peer(0);
    let Outcome::Success(ResultBody::Released { env, release, .. }) =
        again.exchange(scopes[0].launch("synthetic-granted"), rig.cx)
    else {
        panic!("the granted plan was not served");
    };
    assert!(matches!(release, Release::Granted { used: 2, .. }));
    assert_eq!(digest(env["API_TOKEN"].expose()), digest(&secret(scopes[0].entry())));
    rig.acknowledge(&again);
    assert_eq!(rig.pending(), 0);

    // The same program and argument in project B, from the same client and from another:
    // each is a new request with its own card, and releases B's value only when allowed.
    for client in [0, 1] {
        let other = rig.peer(client);
        other.send(scopes[1].launch("synthetic-granted"));
        rig.wait_pending(1);
        assert!(other.arrived().is_none(), "client {client} is not covered in project B");
        rig.assert_shows(&scopes[1]);
        click("access-deny", rig.cx);
        assert_eq!(answer(other.next(rig.cx)), Err(Code::Denied));
    }
    // Another client asking for project A's granted plan is not covered either.
    let stranger = rig.peer(1);
    stranger.send(scopes[0].launch("synthetic-granted"));
    rig.wait_pending(1);
    rig.assert_shows(&scopes[0]);
    click("access-allow", rig.cx);
    let Outcome::Success(ResultBody::Released { release, .. }) = stranger.next(rig.cx) else {
        panic!("the allowed request was not released");
    };
    assert_eq!(release, Release::Approved, "one approval, not the other client's grant");
    rig.acknowledge(&stranger);
    assert_eq!(rig.app.update(rig.cx, |app, _| app.access_grants()).len(), 1);
    rig.assert_history_holds_no_value();
    rig.finish();
}

/// Criterion 4, first half: a paused project refuses its own requests and interrupts no
/// other project, not even a request that is already waiting.
#[gpui::test]
fn pausing_one_project_leaves_the_other_four_working(cx: &mut TestAppContext) {
    let mut rig = Rig::new(PROJECTS, false, cx);
    let scopes = rig.scopes.clone();
    let mut peers = Vec::new();
    for (client, scope) in scopes.iter().enumerate() {
        let peer = rig.peer(client);
        peer.send(scope.launch("synthetic-argument"));
        rig.wait_pending(client + 1);
        peers.push(peer);
    }
    let paused = 2;
    rig.app.update(rig.cx, |app, cx| {
        app.access_pause_project(&scopes[paused].folder, None, true, cx);
    });
    // The paused project's waiting request is answered at once. The other four still wait
    // on their open connections and are answered one by one.
    assert_eq!(answer(peers[paused].next(rig.cx)), Err(Code::Suspended));
    assert_eq!(rig.pending(), PROJECTS - 1);
    for (client, scope) in scopes.iter().enumerate().filter(|(client, _)| *client != paused) {
        assert!(peers[client].arrived().is_none());
        rig.assert_shows(scope);
        click("access-allow", rig.cx);
        assert_eq!(answer(peers[client].next(rig.cx)), Ok(Rig::own_values(scope)));
        rig.acknowledge(&peers[client]);
    }

    // While paused: its own client and every other client are refused for that project,
    // with no card, and the listing names the paused row.
    for client in [paused, 0] {
        assert_eq!(
            rig.ask(client, &scopes[paused], "synthetic-paused"),
            Err(Code::Suspended)
        );
    }
    let Outcome::Success(ResultBody::Projects { projects, .. }) =
        rig.peer(0).exchange(Operation::ListProjects {}, rig.cx)
    else {
        panic!("no project listing");
    };
    let states: Vec<_> = projects.iter().map(|row| row.state).collect();
    let mut expected = vec![ProjectState::Active; PROJECTS];
    expected[paused] = ProjectState::Paused;
    assert_eq!(states, expected);
    let refused = rig.run(paused, &scopes[paused], "paused-ran").finish(rig.cx);
    assert_eq!(refused.code, Some(3));
    assert!(
        refused.stderr.contains("oxidevault-cli: suspended\n"),
        "{}",
        refused.stderr
    );
    assert!(!scopes[paused].folder.join("paused-ran").exists());
    refused.assert_no_value();

    // The other four keep working with the real terminal client, and with new requests.
    for (client, scope) in scopes.iter().enumerate().filter(|(client, _)| *client != paused) {
        let session = rig.run(client, scope, "ran-beside-pause");
        rig.wait_pending(1);
        rig.assert_shows(scope);
        click("access-allow", rig.cx);
        let ended = session.finish(rig.cx);
        assert_eq!(ended.code, Some(29), "project {client}: {}", ended.stderr);
        assert_eq!(
            fs::read(scope.folder.join("ran-beside-pause")).expect("sentinel"),
            b"ok"
        );
        ended.assert_no_value();
    }

    // Resuming the project serves it again.
    rig.app.update(rig.cx, |app, cx| {
        app.access_pause_project(&scopes[paused].folder, None, false, cx);
    });
    assert_eq!(
        rig.ask(paused, &scopes[paused], "synthetic-resumed"),
        Ok(Rig::own_values(&scopes[paused]))
    );
    rig.assert_history_holds_no_value();
    rig.finish();
}

/// Criterion 4, second half: revoking one client ends that client only.
#[gpui::test]
fn revoking_one_client_leaves_the_other_four_paired(cx: &mut TestAppContext) {
    let mut rig = Rig::new(PROJECTS, false, cx);
    let scopes = rig.scopes.clone();
    let revoked = 3;
    click("access-tab-clients", rig.cx);
    assert_eq!(
        rig.text(&format!("client-label-{revoked}")),
        Some(label(revoked)),
        "rows are in pairing order and show each client's own label"
    );
    confirm(named(format!("access-revoke-{revoked}")), rig.cx);
    assert!(shown(named(format!("client-row-{}", PROJECTS - 2)), rig.cx));
    assert!(!shown(named(format!("client-row-{}", PROJECTS - 1)), rig.cx));
    let labels: Vec<_> = (0..PROJECTS - 1)
        .filter_map(|row| rig.text(&format!("client-label-{row}")))
        .collect();
    let kept: Vec<_> = (0..PROJECTS).filter(|client| *client != revoked).map(label).collect();
    assert_eq!(labels, kept);

    for (client, scope) in scopes.iter().enumerate() {
        // Every token file is still on disk: the desktop decides which one it accepts.
        assert!(rig.token_folder(client).join("terminal.pair").is_file());
        let (_, login) = rig.login(client);
        let status = Running::start(&mut rig.terminal(client, &scope.folder, &["status", "--json"])).finish(rig.cx);
        status.assert_no_value();
        let facts: serde_json::Value = serde_json::from_str(&status.stdout[0]).expect("status --json parses");
        if client == revoked {
            assert!(matches!(login, Outcome::Failure(Code::Unpaired)));
            assert_eq!(status.code, Some(3));
            assert_eq!((&facts["pair"], &facts["ready"]), (&"unpaired".into(), &false.into()));
            let run = rig.run(client, scope, "revoked-ran").finish(rig.cx);
            assert_eq!(run.code, Some(3));
            assert!(run.stderr.starts_with("oxidevault-cli: unpaired\n"), "{}", run.stderr);
            assert!(!scope.folder.join("revoked-ran").exists());
            assert_eq!(rig.pending(), 0, "a revoked client reaches no card");
        } else {
            assert!(matches!(login, Outcome::Success(ResultBody::Session { .. })));
            assert_eq!(status.code, Some(0), "client {client}: {}", status.stderr);
            assert_eq!((&facts["pair"], &facts["ready"]), (&"paired".into(), &true.into()));
            assert_eq!(
                rig.ask(client, scope, "synthetic-kept"),
                Ok(Rig::own_values(scope)),
                "client {client} still works"
            );
        }
    }
    rig.assert_history_holds_no_value();
    rig.finish();
}

/// Criterion 5: the activity list filters by project and by client, and both combine with
/// the operation filter.
#[gpui::test]
fn the_activity_list_filters_by_project_and_by_client(cx: &mut TestAppContext) {
    let mut rig = Rig::new(3, false, cx);
    let scopes = rig.scopes.clone();
    // Runs as (client, project): client 1 works in two projects, project 0 has two clients.
    let runs = [(0, 0), (1, 1), (1, 0), (2, 2), (1, 1)];
    for (client, project) in runs {
        assert!(rig.ask(client, &scopes[project], "synthetic-run").is_ok());
    }
    click("access-tab-clients", rig.cx);
    let short: Vec<String> = (0..3)
        .map(|row| rig.text(&format!("client-id-{row}")).expect("client identifier"))
        .collect();
    click("access-tab-activity", rig.cx);
    let all = rig.activity();
    let names = |rig: &mut Rig<'_>| -> Vec<Option<String>> {
        (0..PROJECTS)
            .map(|index| rig.text(&format!("activity-project-{index}")))
            .collect()
    };
    assert_eq!(
        names(&mut rig),
        scopes.iter().map(|scope| Some(scope.path())).collect::<Vec<_>>(),
        "one choice per project folder"
    );
    for client in 0..3 {
        let said = rig.text(&format!("activity-client-{client}")).expect("client choice");
        assert!(
            said.starts_with(&label(client)),
            "the choice leads with the client's own label"
        );
    }
    let about = |row: &(String, String), project: usize| row.1.ends_with(&scopes[project].path());
    let by = |row: &(String, String), client: usize| row.0.contains(&short[client]) || row.1.contains(&short[client]);
    let ran = |client: Option<usize>, project: Option<usize>| {
        runs.iter()
            .filter(|(c, p)| client.is_none_or(|client| *c == client) && project.is_none_or(|project| *p == project))
            .count()
    };

    // One project: its two binds and its runs, and nothing about another folder.
    for project in 0..PROJECTS {
        click(named(format!("activity-project-{project}")), rig.cx);
        assert!(shown(named(format!("activity-project-selected-{project}")), rig.cx));
        let rows = rig.activity();
        if rows.is_empty() {
            panic!("project {project} has history");
        }
        assert!(
            rows.iter().all(|row| about(row, project)),
            "only rows of project {project}"
        );
        assert_eq!(rows.len(), 2 + ran(None, Some(project)));
    }
    click("activity-project-all", rig.cx);
    assert!(shown("activity-project-selected-all", rig.cx));
    assert_eq!(rig.activity(), all, "All restores every row");

    // One client: its pairing and its runs, and no other client's.
    for client in 0..3 {
        click(named(format!("activity-client-{client}")), rig.cx);
        let rows = rig.activity();
        assert!(rows.iter().all(|row| by(row, client)), "only rows of client {client}");
        assert_eq!(rows.len(), 1 + ran(Some(client), None));
    }
    click("activity-client-all", rig.cx);
    assert_eq!(rig.activity(), all, "All restores every row");

    // Project and client together, then with the operation filter as well.
    click("activity-project-0", rig.cx);
    click("activity-client-1", rig.cx);
    let rows = rig.activity();
    assert_eq!(rows.len(), ran(Some(1), Some(0)));
    assert!(rows.iter().all(|row| about(row, 0) && by(row, 1)));
    click("activity-filter-run", rig.cx);
    assert_eq!(rig.activity(), rows, "every row left is a run");
    click("activity-client-all", rig.cx);
    assert_eq!(
        rig.activity().len(),
        ran(None, Some(0)),
        "runs of project 0 by any client"
    );
    click("activity-filter-bind", rig.cx);
    assert_eq!(rig.activity().len(), 2, "the binds of project 0");
    // The desktop bound the aliases, so no client has a bind row: the list says so.
    click("activity-client-1", rig.cx);
    assert!(rig.activity().is_empty() && shown("activity-empty", rig.cx));
    let next = rig.text("activity-next").expect("next step under the filters");
    assert!(next.contains("Choose All"), "{next}");
    for filter in ["activity-filter-all", "activity-project-all", "activity-client-all"] {
        click(filter, rig.cx);
    }
    assert_eq!(rig.activity(), all, "All in each filter restores every row");

    // No row, filtered or not, holds a field value.
    for entry in 0..2 * PROJECTS {
        for value in [login(entry), secret(entry)] {
            assert!(
                all.iter()
                    .all(|(caller, scope)| !caller.contains(&value) && !scope.contains(&value)),
                "a field value reached a history row"
            );
        }
    }
    rig.assert_history_holds_no_value();
    rig.finish();
}
