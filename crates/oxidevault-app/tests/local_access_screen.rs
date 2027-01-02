//! Drive the project-first local access screen through its controls: projects, the binding
//! picker, requests from a paired terminal, clients, browser registration and history.
//! Every vault, folder and profile is synthetic and lives in a temporary directory.
//!
//! @see docs/specs/300-local-access/spec.md [FR-1]
//! @see docs/specs/300-local-access/design.md [DES-OVR]
//! @see docs/specs/310-project-bindings/spec.md [FR-3]
//! @see docs/specs/310-project-bindings/design.md [DES-BIND]
//! @see docs/specs/320-approvals/spec.md [FR-3]
//! @see docs/specs/320-approvals/design.md [DES-GRANT]
#![cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext, VisualTestContext};
use oxidevault_access::protocol::{self, Bearer, Code, Operation, Outcome, Reply, Request, ResultBody, Role};
use oxidevault_access::transport;
use oxidevault_app::app::OxideVault;
use oxidevault_app::dialogs::Prompt;
use oxidevault_app::session::Session;
use oxidevault_app::{actions, prefs};
use oxidevault_core::{Command, Credentials, CustomField, EntryEdit, EntryId, Outcome as VaultOutcome, VaultService};

#[path = "support/access_flow.rs"]
mod access_flow;
#[path = "support/access_ui.rs"]
mod access_ui;
use access_flow::{add_project, allow_for, bind, confirm, named, shown};
use access_ui::{click, click_at_once, draw, open, wait_for};

/// The preferences override is one per process, so the tests here take turns.
static PREFS: std::sync::Mutex<()> = std::sync::Mutex::new(());

const TABS: [&str; 4] = [
    "access-tab-projects",
    "access-tab-clients",
    "access-tab-browser",
    "access-tab-activity",
];
/// Stored in protected fields. It must never reach the screen's journal.
const MARKER: &str = "synthetic-marker-value";

struct Desk<'a> {
    _temp: tempfile::TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
    root: PathBuf,
    profile: PathBuf,
    app: Entity<OxideVault>,
    session: Entity<Session>,
    cx: &'a mut VisualTestContext,
}

fn field(name: &str) -> CustomField {
    CustomField {
        name: name.into(),
        value: MARKER.to_owned().into(),
        protected: true,
    }
}

/// A vault with two entries. The first has one custom field and several fields that must
/// never be offered: notes, a one-time-code field and a passkey field.
fn make_vault(path: &Path) {
    let mut service = VaultService::create(
        path,
        Credentials::password("ov-fixture-password".to_owned().into()),
        "Screen sample",
    )
    .expect("create synthetic vault");
    let VaultOutcome::Tree(root) = service.execute(Command::Tree).expect("root group") else {
        panic!("missing root group");
    };
    for (title, custom_fields) in [
        (
            "Synthetic database",
            vec![field("Synthetic token"), field("otp"), field("KPEX_PASSKEY_SYNTHETIC")],
        ),
        ("Synthetic service", vec![]),
    ] {
        service
            .execute(Command::CreateEntry {
                group: root.id,
                edit: EntryEdit {
                    title: title.into(),
                    username: "synthetic-user".into(),
                    password: MARKER.to_owned().into(),
                    url: "https://synthetic.invalid/login".into(),
                    notes: "synthetic notes".into(),
                    custom_fields,
                    ..Default::default()
                },
            })
            .expect("add synthetic entry");
    }
    service.execute(Command::Save).expect("save synthetic vault");
}

fn desk<'a>(fixture: Option<&str>, cx: &'a mut TestAppContext) -> Desk<'a> {
    let guard = PREFS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::Builder::new()
        .prefix("ov-scr-")
        .tempdir_in("/private/tmp")
        .expect("short private temporary directory");
    let root = temp.path().canonicalize().expect("canonical temporary directory");
    let profile = root.join("profile");
    let vault = root.join("vault.kdbx");
    match fixture {
        Some(name) => {
            let source = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/kdbx")
                .join(name);
            fs::copy(source, &vault).expect("synthetic KDBX");
        }
        None => make_vault(&vault),
    }
    prefs::set_file_override(root.join("prefs.conf"));
    let (app, cx) = open(vault, profile.clone(), cx);
    let session = app.read_with(cx, |app, _| app.session()).expect("session");
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(2000.)));
    cx.dispatch_action(actions::LocalAccess);
    Desk {
        _temp: temp,
        _guard: guard,
        root,
        profile,
        app,
        session,
        cx,
    }
}

fn project(root: &Path, name: &str, templates: &[(&str, &str)]) -> PathBuf {
    let folder = root.join(name);
    fs::create_dir(&folder).expect("project folder");
    for (file, text) in templates {
        fs::write(folder.join(file), text).expect("synthetic template");
    }
    folder
}

/// One connection to the desktop's real local socket, served from a worker thread.
struct Peer {
    requests: mpsc::Sender<Operation>,
    replies: mpsc::Receiver<io::Result<Reply>>,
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
                    let request = Request::new(&format!("r{seq}"), operation)?;
                    protocol::write_request(&mut stream, &request)?;
                    let result = protocol::read_reply(&mut stream)?;
                    assert_eq!(result.id(), request.id());
                    Ok(result)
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

    fn send(&self, operation: Operation) {
        self.requests.send(operation).expect("worker receives operation");
    }

    fn next(&self, cx: &mut VisualTestContext) -> Outcome {
        self.next_reply(cx).into_outcome()
    }

    /// The next reply as sent, with the wait a refusal states.
    fn next_reply(&self, cx: &mut VisualTestContext) -> Reply {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            match self.replies.try_recv() {
                Ok(result) => return result.expect("desktop reply"),
                Err(mpsc::TryRecvError::Disconnected) => panic!("worker exited before replying"),
                Err(mpsc::TryRecvError::Empty) => {}
            }
            assert!(Instant::now() < end, "desktop request deadline");
            cx.background_executor.advance_clock(Duration::from_millis(50));
            draw(cx);
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn exchange(&self, operation: Operation, cx: &mut VisualTestContext) -> Outcome {
        self.send(operation);
        self.next(cx)
    }
}

/// Pair a terminal through the screen's controls and return an authenticated connection.
fn paired_terminal(ipc: &Path, cx: &mut VisualTestContext) -> Peer {
    click("access-pair-terminal", cx);
    let first = Peer::open(ipc);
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
    wait_for("access-allow", cx);
    assert!(!shown("access-allow-for", cx), "a pairing card never offers a time");
    click("access-allow", cx);
    let Outcome::Success(ResultBody::Paired { bearer }) = first.next(cx) else {
        panic!("expected enrolled terminal")
    };
    drop(first);
    let terminal = Peer::open(ipc);
    let bearer = Bearer::new(bearer.expose().to_owned()).expect("synthetic enrollment");
    assert!(matches!(
        terminal.exchange(
            Operation::Authenticate {
                role: Role::Terminal,
                bearer,
                build: "synthetic-build".into(),
            },
            cx
        ),
        Outcome::Success(ResultBody::Session { .. })
    ));
    terminal
}

fn show(project: &Path, environment: Option<&str>) -> Operation {
    Operation::ShowProject {
        project: project.to_str().expect("test path").into(),
        environment: environment.map(str::to_owned),
    }
}

fn journal(profile: &Path) -> String {
    fs::read_to_string(profile.join("policy.log")).expect("local access journal")
}

#[gpui::test]
fn three_aliases_are_bound_across_two_entries_and_two_environments(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        cx,
        ..
    } = desk(None, cx);
    let folder = project(
        &root,
        "sample-project",
        &[
            (
                ".env.oxidevault",
                "DB_PASSWORD={{db_password}}\nDB_COPY={{db_password}}\nAPI_TOKEN={{api_token}}\nPLAIN=literal\n",
            ),
            (".env.oxidevault.staging", "DB_PASSWORD={{db_password}}\n"),
        ],
    );
    // Off: one primary action and nothing else to do.
    assert!(shown("access-status-off", cx));
    assert!(!shown("access-guide", cx));
    click("access-enable", cx);
    assert!(shown("access-status-enabled", cx));
    // First run: a three-step guide, and each empty area says what to do next.
    for part in [
        "access-guide",
        "guide-step-1-done",
        // The first step that is not done is Now. The guide marks the next step, not only a list.
        "guide-step-2-now",
        "guide-step-3-todo",
        "access-pair-terminal",
        "projects-empty",
    ] {
        assert!(shown(part, cx), "{part}");
    }

    // An invalid environment name is refused before any folder is chosen.
    click("access-environment", cx);
    cx.simulate_input("Not Valid");
    click("access-add-project", cx);
    assert!(shown("access-notice-failed", cx));
    assert!(shown("projects-empty", cx));
    click("access-environment", cx);
    cx.simulate_keystrokes("cmd-a backspace");

    // Default environment: every alias is listed with its keys and state.
    add_project(&folder, None, cx);
    for part in [
        "project-state-template-read",
        "alias-state-db_password-not-bound",
        "alias-key-db_password-DB_PASSWORD",
        "alias-key-db_password-DB_COPY",
        "alias-state-api_token-not-bound",
        "alias-key-api_token-API_TOKEN",
    ] {
        assert!(shown(part, cx), "{part}");
    }
    assert!(!shown("alias-row-2", cx), "a literal key is not an alias");
    assert!(!shown("project-run-line", cx));

    // The picker starts with no entry, lists titles only and offers eligible fields only.
    click("alias-bind-db_password", cx);
    assert!(shown("picker-entry-0", cx) && shown("picker-entry-1", cx));
    assert!(!shown("picker-chosen-entry", cx) && !shown("picker-field-0", cx));
    click("picker-search", cx);
    cx.simulate_input("no such title");
    assert!(shown("picker-no-match", cx));
    cx.simulate_keystrokes("cmd-a backspace");
    cx.simulate_input("synthetic DATA");
    assert!(shown("picker-entry-0", cx) && !shown("picker-entry-1", cx));
    click("picker-entry-0", cx);
    assert!(shown("picker-chosen-entry", cx));
    for offered in ["password", "username", "url", "synthetic-token"] {
        assert!(shown(named(format!("picker-field-{offered}")), cx), "{offered}");
    }
    for withheld in ["title", "notes", "otp", "kpex_passkey_synthetic"] {
        assert!(!shown(named(format!("picker-field-{withheld}")), cx), "{withheld}");
    }
    assert!(shown("picker-field-3", cx) && !shown("picker-field-4", cx));
    // Cancel changes nothing.
    click("picker-field-password", cx);
    click("picker-cancel", cx);
    assert!(shown("alias-state-db_password-not-bound", cx));
    assert!(!journal(&profile).contains("\"bind\""));

    bind("db_password", "Synthetic database", "Password", cx);
    assert!(shown("alias-state-db_password-ready", cx));
    assert!(shown("alias-bound-db_password", cx) && shown("alias-unbind-db_password", cx));
    assert!(!shown("project-run-line", cx));
    // A custom field of the second entry.
    bind("api_token", "Synthetic database", "Synthetic token", cx);
    assert!(shown("alias-state-api_token-ready", cx));
    // Change it to a field of the other entry. The alias keeps one binding.
    bind("api_token", "Synthetic service", "Password", cx);
    assert!(shown("alias-state-api_token-ready", cx));
    assert!(shown("project-run-line", cx));
    click("project-back", cx);
    assert!(shown("project-ready-0-2-2", cx));

    // The staging environment of the same folder is its own row with its own bindings.
    add_project(&folder, Some("staging"), cx);
    assert!(shown("alias-state-db_password-not-bound", cx));
    assert!(!shown("alias-state-api_token-not-bound", cx) && !shown("alias-row-1", cx));
    bind("db_password", "Synthetic service", "UserName", cx);
    assert!(shown("alias-state-db_password-ready", cx));
    assert!(shown("project-run-line", cx));
    click("project-back", cx);
    assert!(shown("project-ready-0-2-2", cx) && shown("project-ready-1-1-1", cx));

    // Unbind and remove act on what the row names.
    click("project-row-0", cx);
    confirm("alias-unbind-api_token", cx);
    assert!(shown("alias-state-api_token-not-bound", cx));
    assert!(!shown("project-run-line", cx));
    click("project-back", cx);
    assert!(shown("project-ready-0-1-2", cx));
    click("project-row-1", cx);
    confirm("project-remove", cx);
    assert!(shown("project-ready-0-1-2", cx) && !shown("project-row-1", cx));

    // Escape leaves the alias list before it leaves the screen.
    click("project-row-0", cx);
    cx.simulate_keystrokes("escape");
    assert!(shown("project-row-0", cx) && shown("local-access-panel", cx));

    let text = journal(&profile);
    assert!(!text.contains(MARKER), "no field value reaches the journal");
    assert!(text.contains("\"bind\"") && text.contains("\"unbind\""));
    click("access-disable", cx);
    assert!(shown("access-status-off", cx));
}

#[gpui::test]
fn a_folder_named_by_a_terminal_waits_for_add_and_declining_reads_nothing(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        cx,
        ..
    } = desk(None, cx);
    let folder = project(
        &root,
        "named-project",
        &[(
            ".env.oxidevault",
            "DB_PASSWORD={{db_password}}\nAPI_TOKEN={{api_token}}\n",
        )],
    );
    let absent = root.join("absent-project");
    click("access-enable", cx);
    let terminal = paired_terminal(&profile.join("ipc"), cx);
    assert!(shown("guide-step-2-done", cx) && shown("guide-step-3-now", cx));

    // A folder that does not exist is shown as sent. Nothing can have been read from it.
    assert!(matches!(
        terminal.exchange(show(&absent, Some("staging")), cx),
        Outcome::Success(ResultBody::Shown)
    ));
    wait_for("project-request-0", cx);
    for tab in TABS {
        click(tab, cx);
        assert!(shown("project-request-0", cx), "{tab}");
        assert!(shown("project-request-add-0", cx) && shown("project-request-decline-0", cx));
    }
    click("access-tab-projects", cx);
    click("project-request-decline-0", cx);
    assert!(!shown("project-request-0", cx));
    assert!(shown("projects-empty", cx));

    // Declining a real folder adds no project, so its template is never opened.
    assert!(matches!(
        terminal.exchange(show(&folder, None), cx),
        Outcome::Success(ResultBody::Shown)
    ));
    wait_for("project-request-0", cx);
    click("project-request-decline-0", cx);
    assert!(shown("projects-empty", cx) && !shown("project-row-0", cx));
    // Not now is answered `declined` with the whole seconds left of the quiet time, through
    // the real endpoint.
    terminal.send(Operation::CheckBindings {
        project: folder.to_str().expect("test path").into(),
        environment: None,
    });
    let checked = terminal.next_reply(cx);
    let waited = checked.retry_after_s().expect("the wait is stated");
    assert!((1..=30).contains(&waited), "{waited}");
    assert!(matches!(checked.into_outcome(), Outcome::Failure(Code::Declined)));

    // A request the user just dismissed is not shown again when the terminal repeats it.
    // The terminal receives the decision, and no card comes back for half a minute.
    terminal.send(show(&folder, None));
    let repeated = terminal.next_reply(cx);
    assert!(
        repeated
            .retry_after_s()
            .is_some_and(|seconds| (1..=waited).contains(&seconds))
    );
    assert!(matches!(repeated.into_outcome(), Outcome::Failure(Code::Declined)));
    cx.background_executor.advance_clock(Duration::from_secs(2));
    draw(cx);
    assert!(!shown("project-request-0", cx) && shown("projects-empty", cx));
    cx.background_executor.advance_clock(Duration::from_secs(30));

    // Confirming from another tab adds it and opens its alias list on the Projects tab.
    assert!(matches!(
        terminal.exchange(show(&folder, None), cx),
        Outcome::Success(ResultBody::Shown)
    ));
    wait_for("project-request-0", cx);
    click("access-tab-activity", cx);
    click("project-request-add-0", cx);
    for part in [
        "access-tab-selected-projects",
        "project-path",
        "project-state-template-read",
        "alias-state-db_password-not-bound",
        "alias-key-db_password-DB_PASSWORD",
        "alias-state-api_token-not-bound",
        "alias-key-api_token-API_TOKEN",
    ] {
        assert!(shown(part, cx), "{part}");
    }
    // The guide stays until the track is complete: the project is added, no alias is bound yet.
    assert!(!shown("project-request-0", cx) && shown("access-guide", cx) && shown("guide-step-4-now", cx));

    // A known project named again by the terminal is brought forward inside the screen.
    click("project-back", cx);
    click("access-tab-clients", cx);
    assert!(shown("access-tab-selected-clients", cx) && shown("client-row-0", cx));
    assert!(matches!(
        terminal.exchange(show(&folder, None), cx),
        Outcome::Success(ResultBody::Shown)
    ));
    wait_for("project-path", cx);
    assert!(shown("access-tab-selected-projects", cx) && !shown("project-request-0", cx));
    click("access-disable", cx);
}

fn create(session: &Entity<Session>, title: &str, cx: &mut VisualTestContext) -> EntryId {
    session.update(cx, |s, cx| {
        let group = s.tree.as_ref().expect("group tree").id;
        let edit = EntryEdit {
            title: title.into(),
            username: "synthetic-user".into(),
            password: MARKER.to_owned().into(),
            custom_fields: vec![field("Synthetic token")],
            ..Default::default()
        };
        match s.execute(Command::CreateEntry { group, edit }, cx).expect("add entry") {
            VaultOutcome::Created(id) => id,
            _ => panic!("expected the new entry"),
        }
    })
}

fn edit(session: &Entity<Session>, id: EntryId, change: impl FnOnce(&mut EntryEdit), cx: &mut VisualTestContext) {
    session.update(cx, |s, cx| {
        s.select(Some(id), cx);
        let mut edit = EntryEdit::from(s.detail.as_ref().expect("entry detail"));
        change(&mut edit);
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("edit entry");
    });
}

#[gpui::test]
fn each_broken_binding_and_a_moved_project_show_their_own_state(cx: &mut TestAppContext) {
    // This vault has its recycle bin on, so a deleted entry is recycled before it is gone.
    let Desk {
        _temp,
        _guard,
        root,
        session,
        cx,
        ..
    } = desk(Some("recycle-bin-sample.kdbx"), cx);
    let folder = project(
        &root,
        "states-project",
        &[(
            ".env.oxidevault",
            "A={{steady}}\nB={{gone_field}}\nC={{recycled}}\nD={{expired}}\nE={{deleted}}\nF={{dropped}}\n",
        )],
    );
    let moving = project(&root, "moving-project", &[(".env.oxidevault", "A={{steady}}\n")]);
    let titles = ["Steady", "Gone field", "Recycled", "Expired", "Deleted"].map(|name| format!("Screen state {name}"));
    let ids: Vec<EntryId> = titles.iter().map(|title| create(&session, title, cx)).collect();
    click("access-enable", cx);
    add_project(&folder, None, cx);
    bind("steady", &titles[0], "Password", cx);
    bind("gone_field", &titles[1], "Synthetic token", cx);
    bind("recycled", &titles[2], "Password", cx);
    bind("expired", &titles[3], "Password", cx);
    bind("deleted", &titles[4], "Password", cx);
    bind("dropped", &titles[0], "UserName", cx);
    for alias in ["steady", "gone_field", "recycled", "expired", "deleted", "dropped"] {
        assert!(shown(named(format!("alias-state-{alias}-ready")), cx), "{alias}");
    }
    assert!(shown("project-run-line", cx));

    edit(&session, ids[1], |edit| edit.custom_fields.clear(), cx);
    session.update(cx, |s, cx| {
        s.execute(Command::DeleteEntry(ids[2]), cx).expect("recycle");
    });
    edit(&session, ids[3], |edit| edit.expires = Some(1), cx);
    session.update(cx, |s, cx| {
        s.execute(Command::DeleteEntry(ids[4]), cx).expect("recycle");
        s.execute(Command::DeleteEntry(ids[4]), cx)
            .expect("delete from the bin");
    });
    fs::write(
        folder.join(".env.oxidevault"),
        "A={{steady}}\nB={{gone_field}}\nC={{recycled}}\nD={{expired}}\nE={{deleted}}\n",
    )
    .expect("drop one alias from the template");
    // Returning to the tab reads the template again.
    click("access-tab-projects", cx);
    for state in [
        "alias-state-steady-ready",
        "alias-state-gone_field-field-missing",
        "alias-state-recycled-entry-in-recycle-bin",
        "alias-state-expired-entry-expired",
        "alias-state-deleted-entry-deleted",
        "alias-state-dropped-not-in-template",
    ] {
        assert!(shown(state, cx), "{state}");
    }
    // A binding the template no longer names can only be removed.
    assert!(shown("alias-unbind-dropped", cx) && !shown("alias-bind-dropped", cx));
    assert!(shown("alias-bind-recycled", cx) && shown("alias-unbind-recycled", cx));
    assert!(!shown("project-run-line", cx));
    confirm("alias-unbind-dropped", cx);
    assert!(!shown("alias-state-dropped-not-in-template", cx));
    click("project-back", cx);
    assert!(shown("project-ready-0-1-5", cx));

    // A project whose folder moved keeps its row and says so.
    add_project(&moving, None, cx);
    bind("steady", &titles[0], "Password", cx);
    assert!(shown("project-state-template-read", cx));
    fs::rename(&moving, root.join("moved-project")).expect("move the project folder");
    click("access-tab-projects", cx);
    assert!(shown("project-state-folder-moved-or-missing", cx));
    assert!(shown("alias-state-steady-ready", cx));
    assert!(shown("alias-unbind-steady", cx) && !shown("alias-bind-steady", cx));
    click("project-back", cx);
    assert!(shown("project-row-state-0-folder-moved-or-missing", cx));

    // The other template faults read differently again.
    fs::write(folder.join(".env.oxidevault"), "not a template line\n").expect("invalid template");
    click("project-row-1", cx);
    assert!(shown("project-state-template-file-cannot-be-used", cx));
    fs::remove_file(folder.join(".env.oxidevault")).expect("remove the template");
    click("access-tab-projects", cx);
    assert!(shown("project-state-template-file-missing", cx));
    click("access-disable", cx);
}

#[gpui::test]
fn a_pending_request_is_answered_from_every_tab(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        cx,
        ..
    } = desk(None, cx);
    let folder = project(&root, "open-project", &[(".env.oxidevault", "A={{sample}}\n")]);
    let ipc = profile.join("ipc");
    click("access-enable", cx);
    add_project(&folder, None, cx);
    click("access-pair-terminal", cx);
    let peer = Peer::open(&ipc);
    let Outcome::Success(ResultBody::PairCode { code }) = peer.exchange(
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Terminal,
            label: None,
        },
        cx,
    ) else {
        panic!("expected comparison code")
    };
    assert!(shown("pairing-code", cx));
    peer.send(Operation::PairConfirm { code });
    wait_for("access-allow", cx);
    let card = ["access-pending", "approval-remaining", "access-deny", "access-allow"];
    // The alias list and the picker of a project are open below the card.
    for part in card {
        assert!(shown(part, cx), "{part} above the alias list");
    }
    click("alias-bind-sample", cx);
    for part in card {
        assert!(shown(part, cx), "{part} above the picker");
    }
    click("picker-cancel", cx);
    for tab in TABS {
        click(tab, cx);
        for part in card {
            assert!(shown(part, cx), "{part} on {tab}");
        }
    }
    // The time left counts down while the card waits.
    let before = journal(&profile);
    cx.background_executor.advance_clock(Duration::from_secs(3));
    draw(cx);
    assert!(shown("access-pending", cx));
    // Escape denies the request and stays on the screen.
    cx.simulate_keystrokes("escape");
    assert!(matches!(peer.next(cx), Outcome::Failure(Code::Denied)));
    assert!(!shown("access-pending", cx) && shown("local-access-panel", cx));
    assert_ne!(journal(&profile), before, "the denial is recorded");
    click("access-disable", cx);
}

#[gpui::test]
fn clients_browser_registration_and_history_have_their_own_tabs(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    click("access-enable", cx);
    click("access-tab-clients", cx);
    assert!(shown("clients-empty", cx));
    click("access-pair-label", cx);
    cx.simulate_input("Synthetic build terminal");
    let terminal = paired_terminal(&profile.join("ipc"), cx);
    assert!(!app.read_with(cx, |app, cx| app.displayed_pairing_code_matches("", cx)));
    for part in ["client-row-0", "client-role-0-terminal", "access-revoke-0"] {
        assert!(shown(part, cx), "{part}");
    }
    // With a pair in place the pairing controls live on this tab.
    assert!(shown("access-pair-terminal", cx) && shown("access-pair-browser", cx));
    click("access-tab-projects", cx);
    assert!(!shown("access-pair-terminal", cx) && shown("guide-step-2-done", cx));

    // History lists every operation and filters by one.
    click("access-tab-activity", cx);
    assert!(shown("activity-row-0-pair-done", cx));
    assert!(shown("activity-row-1-pair-request-approved", cx));
    assert!(shown("activity-row-2-enable-done", cx) && !shown("activity-row-3", cx));
    click("activity-filter-enable", cx);
    assert!(shown("activity-row-0-enable-done", cx) && !shown("activity-row-1", cx));
    click("activity-filter-fill", cx);
    assert!(shown("activity-empty", cx) && !shown("activity-row-0", cx));
    click("activity-filter-all", cx);
    assert!(shown("activity-row-2", cx));

    // Revoking closes the pair's connection and is recorded.
    click("access-tab-clients", cx);
    confirm("access-revoke-0", cx);
    assert!(shown("clients-empty", cx) && !shown("client-row-0", cx));
    terminal.send(show(Path::new("/synthetic/project"), None));
    cx.background_executor.advance_clock(Duration::from_millis(300));
    draw(cx);
    assert!(!shown("project-request-0", cx), "a revoked pair cannot ask");
    click("access-tab-activity", cx);
    click("activity-filter-revoke", cx);
    assert!(shown("activity-row-0-revoke-done", cx) && !shown("activity-row-1", cx));

    // Browser registration works on a home folder below the temporary profile.
    click("access-tab-browser", cx);
    // A browser that is not installed sits under a collapsed group: open it to act on one.
    assert!(!shown("browser-absent-group", cx));
    click("browser-absent-toggle", cx);
    assert!(shown("browser-absent-group", cx));
    assert!(shown("browser-state-chrome-browser-not-found", cx));
    assert!(shown("browser-state-firefox-browser-not-found", cx));
    click("browser-register-chromium", cx);
    cx.run_until_parked();
    assert!(shown("access-notice-failed", cx), "a missing helper is reported");
    let home = profile.join("home");
    fs::create_dir_all(home.join("Library/Application Support/Google/Chrome")).expect("browser folder");
    let helper = profile.join("oxidevault-native-host");
    fs::write(&helper, b"synthetic").expect("synthetic helper");
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).expect("helper mode");
    click("access-tab-browser", cx);
    assert!(shown("browser-state-chrome-not-registered", cx));
    assert!(!shown("browser-remove-chrome", cx));
    click("browser-register-chrome", cx);
    wait_for("browser-state-chrome-registered", cx);
    assert!(!shown("access-notice-failed", cx));
    let manifest =
        home.join("Library/Application Support/Google/Chrome/NativeMessagingHosts/dev.oxidevault.browser.json");
    assert!(manifest.is_file());
    click("browser-remove-chrome", cx);
    wait_for("browser-state-chrome-not-registered", cx);
    assert!(!manifest.exists());
    click("access-disable", cx);
}

fn journal_bytes(profile: &Path) -> Vec<u8> {
    fs::read(profile.join("policy.log")).expect("local access journal")
}

fn notice(app: &Entity<OxideVault>, cx: &mut VisualTestContext) -> (String, bool) {
    draw(cx);
    app.read_with(cx, OxideVault::access_notice)
        .expect("a notice is on screen")
}

fn confirmation(app: &Entity<OxideVault>, cx: &mut VisualTestContext) -> (String, String, String) {
    draw(cx);
    app.read_with(cx, OxideVault::access_confirmation)
        .expect("a confirmation is open")
}

#[gpui::test]
fn revoke_unbind_and_remove_name_their_target_and_cancel_leaves_the_journal_untouched(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    let folder = project(
        &root,
        "confirm-project",
        &[(
            ".env.oxidevault",
            "DB_PASSWORD={{db_password}}\nAPI_TOKEN={{api_token}}\n",
        )],
    );
    let place = folder.display().to_string();
    click("access-enable", cx);
    click("access-pair-label", cx);
    cx.simulate_input("Synthetic build terminal");
    let _terminal = paired_terminal(&profile.join("ipc"), cx);
    add_project(&folder, None, cx);
    bind("db_password", "Synthetic database", "Password", cx);
    bind("api_token", "Synthetic service", "UserName", cx);
    let before = journal_bytes(&profile);

    // Unbind: the dialog names the alias, its field and the project. Cancel does nothing.
    click("alias-unbind-db_password", cx);
    for part in ["access-confirm", "access-confirm-cancel", "access-confirm-ok"] {
        assert!(shown(part, cx), "{part}");
    }
    let (title, body, button) = confirmation(&app, cx);
    assert_eq!((title.as_str(), button.as_str()), ("Remove this binding?", "Unbind"));
    for name in ["db_password", "Password", place.as_str(), "environment default"] {
        assert!(body.contains(name), "the confirmation names {name}");
    }
    assert!(!body.contains(MARKER));
    click("access-confirm-cancel", cx);
    assert!(!shown("access-confirm", cx), "dialog still open");
    assert!(shown("alias-state-db_password-ready", cx), "alias state missing");
    assert_eq!(journal_bytes(&profile), before, "cancel wrote nothing");
    // Escape closes the dialog without acting and stays on the alias list.
    click("alias-unbind-db_password", cx);
    cx.simulate_keystrokes("escape");
    assert!(!shown("access-confirm", cx) && shown("alias-state-db_password-ready", cx));
    assert_eq!(journal_bytes(&profile), before);

    // Remove project: the dialog names the folder, the environment and the binding count.
    click("project-remove", cx);
    let (title, body, button) = confirmation(&app, cx);
    assert_eq!(
        (title.as_str(), button.as_str()),
        ("Remove this project?", "Remove project")
    );
    for name in [place.as_str(), "environment default", "2 bindings"] {
        assert!(body.contains(name), "the confirmation names {name}");
    }
    click("access-confirm-cancel", cx);
    assert!(shown("project-path", cx) && shown("alias-state-api_token-ready", cx));
    assert_eq!(journal_bytes(&profile), before);

    // Revoke: the dialog names the client label and its role.
    click("access-tab-clients", cx);
    click("access-revoke-0", cx);
    let (title, body, button) = confirmation(&app, cx);
    assert_eq!(
        (title.as_str(), button.as_str()),
        ("Revoke this client?", "Revoke client")
    );
    for name in ["Synthetic build terminal", "Terminal client"] {
        assert!(body.contains(name), "the confirmation names {name}");
    }
    click("access-confirm-cancel", cx);
    assert!(shown("client-row-0", cx) && !shown("clients-empty", cx));
    assert_eq!(
        journal_bytes(&profile),
        before,
        "nothing was revoked, unbound or removed"
    );

    // Confirming performs each action and says what changed.
    confirm("access-revoke-0", cx);
    assert!(shown("clients-empty", cx));
    assert_eq!(
        notice(&app, cx),
        (
            "Revoked Synthetic build terminal. It can no longer send requests.".to_owned(),
            false
        )
    );
    click("access-tab-projects", cx);
    confirm("alias-unbind-db_password", cx);
    assert!(shown("alias-state-db_password-not-bound", cx));
    assert_eq!(notice(&app, cx).0, "Removed the binding of db_password.");
    confirm("project-remove", cx);
    assert!(shown("projects-empty", cx));
    assert_eq!(
        notice(&app, cx).0,
        format!("Removed project {place} (environment default) with 1 binding.")
    );
    let text = journal(&profile);
    assert_ne!(text.as_bytes(), before.as_slice());
    assert!(text.contains("\"revoke\"") && text.contains("\"unbind\""));
    click("access-disable", cx);
}

#[gpui::test]
fn each_change_and_failure_shows_a_notice_and_a_selected_option_carries_a_mark(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    let folder = project(&root, "notice-project", &[(".env.oxidevault", "A={{sample}}\n")]);
    let place = folder.display().to_string();
    let mut seen = vec![];
    let mut said = |app: &Entity<OxideVault>, cx: &mut VisualTestContext| {
        let shown = notice(app, cx);
        seen.push(shown.0.clone());
        shown
    };
    click("access-enable", cx);
    assert_eq!(said(&app, cx), ("Local access is on for this vault.".to_owned(), false));

    // A selected tab carries a check mark. The others do not.
    assert!(shown("access-tab-selected-projects", cx) && !shown("access-tab-selected-activity", cx));
    click("access-tab-activity", cx);
    assert!(shown("access-tab-selected-activity", cx) && !shown("access-tab-selected-projects", cx));
    assert!(shown("activity-filter-selected-all", cx) && !shown("activity-filter-selected-enable", cx));
    click("activity-filter-enable", cx);
    assert!(shown("activity-filter-selected-enable", cx) && !shown("activity-filter-selected-all", cx));
    click("access-tab-projects", cx);

    // A failure names what was not done.
    click("access-environment", cx);
    cx.simulate_input("Not Valid");
    click("access-add-project", cx);
    assert!(said(&app, cx).1, "an invalid environment name is a failure");
    click("access-environment", cx);
    cx.simulate_keystrokes("cmd-a backspace");
    add_project(&root.join("no-such-folder"), None, cx);
    let (text, failed) = said(&app, cx);
    assert!(failed && text.starts_with("Could not add project ") && text.contains("no-such-folder"));

    add_project(&folder, None, cx);
    assert_eq!(
        said(&app, cx),
        (
            format!("Added project {place} (environment default). Bind its aliases below."),
            false
        )
    );

    // In the picker the chosen field and the chosen purpose each carry a mark.
    click("alias-bind-sample", cx);
    click("picker-search", cx);
    cx.simulate_input("Synthetic database");
    click("picker-entry-0", cx);
    assert!(!shown("picker-field-selected-password", cx) && !shown("picker-field-selected-username", cx));
    click("picker-field-password", cx);
    assert!(shown("picker-field-selected-password", cx) && !shown("picker-field-selected-username", cx));
    click("picker-field-username", cx);
    assert!(shown("picker-field-selected-username", cx) && !shown("picker-field-selected-password", cx));
    assert!(shown("picker-purpose-selected-run", cx) && !shown("picker-purpose-selected-workflow", cx));
    click("picker-purpose-workflow", cx);
    assert!(shown("picker-purpose-selected-workflow", cx) && !shown("picker-purpose-selected-run", cx));
    // A workflow binding without a repository is refused, and the notice names the alias.
    click("picker-save", cx);
    let (text, failed) = said(&app, cx);
    assert!(
        failed && text.starts_with("Could not bind sample to the field UserName. "),
        "{text}"
    );
    click("picker-purpose-run", cx);
    click("picker-save", cx);
    assert_eq!(
        said(&app, cx),
        ("Bound sample to the field UserName.".to_owned(), false)
    );

    // Pairing: starting, allowing and denying each say what happened and to which client.
    click("access-pair-label", cx);
    cx.simulate_input("Synthetic notice terminal");
    click("access-pair-terminal", cx);
    assert!(said(&app, cx).0.starts_with("Waiting for a terminal client."));
    let peer = Peer::open(&profile.join("ipc"));
    let Outcome::Success(ResultBody::PairCode { code }) = peer.exchange(
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Terminal,
            label: None,
        },
        cx,
    ) else {
        panic!("expected comparison code")
    };
    let shown_code = code.clone();
    peer.send(Operation::PairConfirm { code });
    wait_for("access-allow", cx);
    click("access-allow", cx);
    assert!(matches!(peer.next(cx), Outcome::Success(ResultBody::Paired { .. })));
    assert_eq!(
        said(&app, cx),
        (
            "Paired Synthetic notice terminal. It is listed under Clients.".to_owned(),
            false
        )
    );
    click("access-tab-clients", cx);
    click("access-pair-browser", cx);
    assert!(said(&app, cx).0.starts_with("Waiting for a browser client."));
    let second = Peer::open(&profile.join("ipc"));
    let Outcome::Success(ResultBody::PairCode { code }) = second.exchange(
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Browser,
            label: None,
        },
        cx,
    ) else {
        panic!("expected comparison code")
    };
    let denied_code = code.clone();
    second.send(Operation::PairConfirm { code });
    wait_for("access-deny", cx);
    click("access-deny", cx);
    assert!(matches!(second.next(cx), Outcome::Failure(Code::Denied)));
    let (text, failed) = said(&app, cx);
    assert!(!failed && text.starts_with("Denied: pairing with "), "{text}");

    // Browser registration: the failure and the success both name the browser.
    click("access-tab-browser", cx);
    click("browser-absent-toggle", cx);
    click("browser-register-chromium", cx);
    cx.run_until_parked();
    let (text, failed) = said(&app, cx);
    assert!(failed && text.contains("Chromium"), "{text}");
    let home = profile.join("home");
    fs::create_dir_all(home.join("Library/Application Support/Google/Chrome")).expect("browser folder");
    let helper = profile.join("oxidevault-native-host");
    fs::write(&helper, b"synthetic").expect("synthetic helper");
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).expect("helper mode");
    click("access-tab-browser", cx);
    click("browser-register-chrome", cx);
    wait_for("browser-state-chrome-registered", cx);
    assert_eq!(
        said(&app, cx),
        ("Chrome is registered for this installation.".to_owned(), false)
    );
    click("browser-remove-chrome", cx);
    wait_for("browser-state-chrome-not-registered", cx);
    assert_eq!(said(&app, cx), ("Chrome registration removed.".to_owned(), false));

    click("access-disable", cx);
    assert!(said(&app, cx).0.starts_with("Local access is off for this vault."));

    click("access-enable", cx);
    let previous = profile.join("before-disable");
    fs::rename(profile.join("policy.log"), &previous).unwrap();
    std::os::unix::fs::symlink(&previous, profile.join("policy.log")).unwrap();
    click("access-disable", cx);
    let (text, failed) = said(&app, cx);
    assert!(failed && text.contains("Local access is off") && text.contains("could not be recorded"));
    assert!(oxidevault_access::transport::connect(&profile.join("ipc")).is_err());

    // No notice repeats a field value or a comparison code.
    assert!(seen.len() >= 14);
    for text in &seen {
        assert!(!text.contains(MARKER), "a notice holds a field value");
        assert!(
            !text.contains(&shown_code) && !text.contains(&denied_code),
            "a notice holds a pairing code"
        );
    }
}

/// A new connection that presents an enrolled terminal's token. One client holds at most four,
/// so a test drops those it has finished with, and the desktop needs a moment to notice.
fn authenticated(ipc: &Path, token: &str, cx: &mut VisualTestContext) -> Peer {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let terminal = Peer::open(ipc);
        let answer = terminal.exchange(
            Operation::Authenticate {
                role: Role::Terminal,
                bearer: Bearer::new(token.to_owned()).expect("synthetic enrollment"),
                build: "synthetic-build".into(),
            },
            cx,
        );
        match answer {
            Outcome::Success(ResultBody::Session { .. }) => return terminal,
            Outcome::Failure(Code::Busy) if Instant::now() < end => {}
            _ => panic!("the terminal is not admitted"),
        }
    }
}

/// Whether a copied text is one of the commands or a template line, and nothing else.
fn allowed_copy(text: &str) -> bool {
    let identifier = |name: &str| {
        let mut bytes = name.bytes();
        bytes.next().is_some_and(|b| b == b'_' || b.is_ascii_alphabetic())
            && bytes.all(|b| b == b'_' || b.is_ascii_alphanumeric())
    };
    let template_line = text.split_once('=').is_some_and(|(key, value)| {
        identifier(key)
            && value
                .strip_prefix("{{")
                .and_then(|rest| rest.strip_suffix("}}"))
                .is_some_and(identifier)
    });
    template_line
        || [
            "oxidevault-cli pair",
            "command -v oxidevault-cli || echo 'CLI missing'",
            "OXIDEVAULT_CLIENT=terminal2 oxidevault-cli pair",
            "oxidevault-cli setup",
            "oxidevault-cli setup --env staging",
            "oxidevault-cli run -- /bin/pwd",
            "oxidevault-cli run --env staging -- /bin/pwd",
        ]
        .contains(&text)
}

/// A run of 64 or more hexadecimal digits, the shape of a pair token.
fn holds_token_shape(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_hexdigit()).any(|run| run.len() >= 64)
}

/// Click every copy control on screen and return what each placed on the clipboard. No
/// copy control may overlap one of the `guarded` areas.
fn copy_everything(
    state: &str,
    guarded: &[&'static str],
    app: &Entity<OxideVault>,
    cx: &mut VisualTestContext,
) -> Vec<(String, String)> {
    draw(cx);
    let controls = app.read_with(cx, OxideVault::access_copy_controls);
    let mut copied = vec![];
    for control in controls {
        let selector = named(control.clone());
        assert!(control.starts_with("copy-"), "{control}");
        draw(cx);
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{state}: {control} is listed and not drawn"));
        for area in guarded {
            if let Some(kept) = cx.debug_bounds(area) {
                assert!(!kept.intersects(&bounds), "{state}: {control} sits inside {area}");
            }
        }
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
        click(selector, cx);
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        assert!(allowed_copy(&text), "{state}: {control} copied an unexpected text");
        assert!(notice(app, cx).0.starts_with("Copied the "), "{state}: {control}");
        copied.push((control, text));
    }
    copied
}

#[gpui::test]
fn every_copy_action_yields_a_command_or_template_line_and_never_a_value_code_or_token(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    let folder = project(
        &root,
        "copy-project",
        &[
            (
                ".env.oxidevault",
                "DB_PASSWORD={{db_password}}\nDB_COPY={{db_password}}\nAPI_TOKEN={{api_token}}\nOLD={{dropped}}\n",
            ),
            (".env.oxidevault.staging", "DB_PASSWORD={{db_password}}\n"),
        ],
    );
    let other = project(&root, "asked-project", &[(".env.oxidevault", "A={{sample}}\n")]);
    let ipc = profile.join("ipc");
    // The areas that must never hold a copy control.
    let guarded: [&'static str; 3] = ["pairing-code", "access-pending", "project-request-0"];
    let mut all: Vec<(String, String)> = vec![];
    let mut codes = vec![];
    let controls = |copied: &[(String, String)]| copied.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
    assert!(cx.read_from_clipboard().is_none(), "opening the screen copies nothing");
    // The empty waiting and grants areas above the tabs, once a project exists.
    let above = ["copy-waiting", "copy-grants"];

    // Off, then the first-run guide with an empty project list.
    assert!(copy_everything("off", &guarded, &app, cx).is_empty());
    click("access-enable", cx);
    let copied = copy_everything("guide", &guarded, &app, cx);
    // The empty waiting and grants areas each offer a copy action for their next step.
    assert_eq!(
        controls(&copied),
        [
            "copy-waiting",
            "copy-grants",
            "copy-cli-check",
            "copy-pair",
            "copy-setup-guide",
            "copy-setup"
        ]
    );
    all.extend(copied);

    // A pairing code on screen, then the approval card that repeats it.
    click("access-pair-terminal", cx);
    let first = Peer::open(&ipc);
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
    codes.push(code.clone());
    assert!(shown("pairing-code", cx));
    assert!(app.read_with(cx, |app, cx| app.displayed_pairing_code_matches(&code, cx)));
    let copied = copy_everything("pairing code shown", &guarded, &app, cx);
    // The empty waiting and grants areas each offer a copy action for their next step.
    assert_eq!(
        controls(&copied),
        [
            "copy-waiting",
            "copy-grants",
            "copy-cli-check",
            "copy-pair",
            "copy-setup-guide",
            "copy-setup"
        ]
    );
    all.extend(copied);
    first.send(Operation::PairConfirm { code });
    wait_for("access-allow", cx);
    assert!(shown("access-pending", cx));
    all.extend(copy_everything("pair approval card", &guarded, &app, cx));
    click("access-allow", cx);
    let Outcome::Success(ResultBody::Paired { bearer }) = first.next(cx) else {
        panic!("expected enrolled terminal")
    };
    let token = bearer.expose().to_owned();
    assert!(holds_token_shape(&token), "the pair token is a long hexadecimal string");
    drop(first);

    // An alias list with unbound aliases: one template line per key.
    add_project(&folder, None, cx);
    let copied = copy_everything("unbound aliases", &guarded, &app, cx);
    for control in [
        "copy-setup",
        "copy-template-db_password-DB_PASSWORD",
        "copy-template-db_password-DB_COPY",
        "copy-template-api_token-API_TOKEN",
        "copy-template-dropped-OLD",
    ] {
        assert!(controls(&copied).iter().any(|name| name == control), "{control}");
    }
    assert!(copied.contains(&(
        "copy-template-db_password-DB_COPY".into(),
        "DB_COPY={{db_password}}".into()
    )));
    all.extend(copied);

    // The picker with a chosen entry and its field names.
    click("alias-bind-db_password", cx);
    all.extend(copy_everything("picker search", &guarded, &app, cx));
    click("picker-search", cx);
    cx.simulate_input("Synthetic database");
    click("picker-entry-0", cx);
    click("picker-field-password", cx);
    // Only the empty areas above the tabs offer a copy: the picker has none of its own.
    assert_eq!(controls(&copy_everything("picker fields", &guarded, &app, cx)), above);
    click("picker-cancel", cx);

    // Bound aliases, the run line, and an alias the template no longer names.
    bind("db_password", "Synthetic database", "Password", cx);
    bind("api_token", "Synthetic database", "Synthetic token", cx);
    bind("dropped", "Synthetic service", "UserName", cx);
    let copied = copy_everything("bound aliases", &guarded, &app, cx);
    assert!(copied.contains(&("copy-run".into(), "oxidevault-cli run -- /bin/pwd".into())));
    all.extend(copied);
    fs::write(
        folder.join(".env.oxidevault"),
        "DB_PASSWORD={{db_password}}\nDB_COPY={{db_password}}\nAPI_TOKEN={{api_token}}\n",
    )
    .expect("drop one alias from the template");
    click("access-tab-projects", cx);
    assert!(shown("alias-state-dropped-not-in-template", cx));
    let copied = copy_everything("alias not in template", &guarded, &app, cx);
    assert!(copied.contains(&("copy-template-dropped-DROPPED".into(), "DROPPED={{dropped}}".into())));
    all.extend(copied);

    // A run approval card that names the values to release.
    let terminal = authenticated(&ipc, &token, cx);
    terminal.send(Operation::Launch {
        masking: oxidevault_access::protocol::Masking::Off,
        project: folder.to_str().expect("test path").into(),
        environment: None,
        executable: "/usr/bin/true".into(),
        argv: vec!["synthetic-argument".into()],
    });
    wait_for("approval-value-0", cx);
    let copied = copy_everything("run approval card", &guarded, &app, cx);
    assert!(
        !copied.is_empty(),
        "the alias list below the card keeps its copy actions"
    );
    all.extend(copied);
    click("access-deny", cx);
    assert!(matches!(terminal.next(cx), Outcome::Failure(Code::Denied)));

    // A named environment: its setup and run lines carry --env.
    click("project-back", cx);
    all.extend(copy_everything("project list", &guarded, &app, cx));
    add_project(&folder, Some("staging"), cx);
    bind("db_password", "Synthetic service", "Password", cx);
    let copied = copy_everything("staging aliases", &guarded, &app, cx);
    assert!(copied.contains(&("copy-setup".into(), "oxidevault-cli setup --env staging".into())));
    assert!(copied.contains(&("copy-run".into(), "oxidevault-cli run --env staging -- /bin/pwd".into())));
    all.extend(copied);

    // A project request card.
    let terminal = authenticated(&ipc, &token, cx);
    assert!(matches!(
        terminal.exchange(show(&other, None), cx),
        Outcome::Success(ResultBody::Shown)
    ));
    wait_for("project-request-0", cx);
    all.extend(copy_everything("project request card", &guarded, &app, cx));
    click("project-request-decline-0", cx);

    // Clients with a second pairing code on screen, then Browser and Activity.
    click("access-tab-clients", cx);
    click("access-pair-browser", cx);
    let second = Peer::open(&ipc);
    let Outcome::Success(ResultBody::PairCode { code }) = second.exchange(
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Browser,
            label: None,
        },
        cx,
    ) else {
        panic!("expected comparison code")
    };
    codes.push(code);
    assert!(shown("pairing-code", cx) && shown("client-row-0", cx));
    let copied = copy_everything("clients", &guarded, &app, cx);
    // With every step but the last recorded, the guide offers the run command to try.
    assert_eq!(
        controls(&copied),
        [
            "copy-waiting",
            "copy-grants",
            "copy-guide-run",
            "copy-cli-check",
            "copy-pair"
        ]
    );
    assert!(
        copied
            .iter()
            .any(|(_, text)| text == "OXIDEVAULT_CLIENT=terminal2 oxidevault-cli pair")
    );
    all.extend(copied);
    click("access-tab-browser", cx);
    assert_eq!(
        controls(&copy_everything("browser", &guarded, &app, cx)),
        ["copy-waiting", "copy-grants", "copy-guide-run"]
    );
    click("access-tab-activity", cx);
    assert!(shown("activity-row-0", cx));
    assert_eq!(
        controls(&copy_everything("activity", &guarded, &app, cx)),
        ["copy-waiting", "copy-grants", "copy-guide-run"]
    );

    // Every shape was produced, and nothing copied holds a value, a code or the token.
    for expected in [
        "oxidevault-cli pair",
        "oxidevault-cli setup",
        "oxidevault-cli setup --env staging",
        "oxidevault-cli run -- /bin/pwd",
        "oxidevault-cli run --env staging -- /bin/pwd",
        "API_TOKEN={{api_token}}",
    ] {
        assert!(
            all.iter().any(|(_, text)| text == expected),
            "{expected} was never copied"
        );
    }
    for (control, text) in &all {
        for value in [
            MARKER,
            "synthetic-user",
            "synthetic notes",
            "synthetic.invalid",
            token.as_str(),
        ] {
            assert!(
                !text.contains(value),
                "{control} copied a field value or the pair token"
            );
        }
        assert!(
            codes.iter().all(|code| !text.contains(code.as_str())),
            "{control} copied a pairing code"
        );
        assert!(!holds_token_shape(text), "{control} copied text shaped like a token");
    }
    // The last thing on the clipboard is still one of the allowed texts.
    let last = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default();
    assert!(allowed_copy(&last));
    click("access-disable", cx);
}

#[gpui::test]
fn locking_or_closing_the_vault_window_clears_its_pending_indicator(cx: &mut TestAppContext) {
    for close_window in [false, true] {
        let Desk {
            _temp,
            _guard,
            profile,
            app,
            session,
            cx,
            ..
        } = desk(None, cx);
        cx.update(|_, cx| cx.set_app_identity("dev.oxidevault.test", "OxideVault"));
        click("access-enable", cx);
        click("access-pair-terminal", cx);
        let peer = Peer::open(&profile.join("ipc"));
        let Outcome::Success(ResultBody::PairCode { code }) = peer.exchange(
            Operation::PairBegin {
                pairing_use: None,
                role: Role::Terminal,
                label: None,
            },
            cx,
        ) else {
            panic!("expected comparison code")
        };
        peer.send(Operation::PairConfirm { code });
        wait_for("access-allow", cx);
        assert_eq!(cx.delivered_system_notifications().len(), 1);
        let before = cx.dismissed_system_notifications().len();
        if close_window {
            drop(app);
            cx.update(|window, _| window.remove_window());
        } else {
            session.update(cx, Session::lock);
            assert!(app.read_with(cx, |app, _| app.unlock_view().is_some()));
        }
        cx.cx.run_until_parked();
        assert!(cx.delivered_system_notifications().is_empty());
        assert_eq!(cx.dismissed_system_notifications().len(), before + 1);
    }
}

#[gpui::test]
fn allow_once_ignores_input_for_half_a_second_after_a_card_appears(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        profile,
        cx,
        ..
    } = desk(None, cx);
    let ipc = profile.join("ipc");
    click("access-enable", cx);
    click("access-pair-terminal", cx);
    let peer = Peer::open(&ipc);
    let Outcome::Success(ResultBody::PairCode { code }) = peer.exchange(
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Terminal,
            label: None,
        },
        cx,
    ) else {
        panic!("expected comparison code")
    };
    peer.send(Operation::PairConfirm { code });
    wait_for("access-allow", cx);
    // The card has just appeared. Allow once shows as held back, and Deny is available.
    assert!(shown("access-allow-guarded", cx) && shown("access-deny", cx));
    let before = journal_bytes(&profile);
    click_at_once("access-allow", cx);
    assert!(shown("access-pending", cx), "the request is still waiting");
    // The keyboard cannot activate it either.
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("space");
    draw(cx);
    cx.background_executor.advance_clock(Duration::from_millis(300));
    assert!(shown("access-allow-guarded", cx), "300 ms after the card appeared");
    click_at_once("access-allow", cx);
    assert!(shown("access-pending", cx) && shown("guide-step-2-now", cx));
    assert!(matches!(peer.replies.try_recv(), Err(mpsc::TryRecvError::Empty)));
    assert_eq!(journal_bytes(&profile), before, "nothing was approved or recorded");
    assert!(!journal(&profile).contains("approved"));

    // Past 500 ms the same click approves.
    cx.background_executor.advance_clock(Duration::from_millis(300));
    assert!(!shown("access-allow-guarded", cx) && shown("access-allow", cx));
    click_at_once("access-allow", cx);
    assert!(matches!(peer.next(cx), Outcome::Success(ResultBody::Paired { .. })));
    assert!(!shown("access-pending", cx) && shown("guide-step-2-done", cx));
    assert!(journal(&profile).contains("approved"));

    // The shortcut opens the ordinary pairing flow. The new card has its own guard.
    click("access-pair-another", cx);
    assert!(shown("access-tab-selected-clients", cx));
    let second = Peer::open(&ipc);
    let Outcome::Success(ResultBody::PairCode { code }) = second.exchange(
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Terminal,
            label: Some("terminal2".into()),
        },
        cx,
    ) else {
        panic!("expected comparison code")
    };
    second.send(Operation::PairConfirm { code });
    wait_for("access-allow", cx);
    assert!(shown("access-allow-guarded", cx));
    click_at_once("access-allow", cx);
    assert!(shown("access-pending", cx) && !shown("client-row-1", cx));
    click_at_once("access-deny", cx);
    assert!(matches!(second.next(cx), Outcome::Failure(Code::Denied)));
    assert!(!shown("access-pending", cx) && !shown("client-row-1", cx));
    click("access-disable", cx);
}

#[gpui::test]
fn add_ignores_input_for_half_a_second_after_a_project_request_appears(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    let folder = project(&root, "guarded-project", &[(".env.oxidevault", "SAMPLE={{sample}}\n")]);
    // Adding a project resolves its folder and reads its template. Neither can happen
    // here while the folder cannot be opened, so a dropped click leaves no trace.
    click("access-enable", cx);
    let terminal = paired_terminal(&profile.join("ipc"), cx);
    assert!(matches!(
        terminal.exchange(show(&folder, None), cx),
        Outcome::Success(ResultBody::Shown)
    ));
    wait_for("project-request-0", cx);
    // The card has just appeared. Add shows as held back, and Not now is available.
    assert!(shown("project-request-add-guarded-0", cx) && shown("project-request-decline-0", cx));
    // The held-back control says why, beside it.
    assert_eq!(
        text(&app, "project-request-add-0-reason", cx).as_deref(),
        Some("Available in a moment, so a stray click cannot add this project.")
    );
    assert!(assert_disabled_controls_state_their_reasons(&app, cx) >= 1);
    let before = journal_bytes(&profile);
    click_at_once("project-request-add-0", cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("space");
    draw(cx);
    cx.background_executor.advance_clock(Duration::from_millis(300));
    assert!(
        shown("project-request-add-guarded-0", cx),
        "300 ms after the card appeared"
    );
    click_at_once("project-request-add-0", cx);
    // The request is still waiting: it was not used up, nothing was added or recorded.
    assert!(shown("project-request-0", cx) && shown("projects-empty", cx));
    assert!(!shown("project-row-0", cx) && !shown("project-path", cx));
    assert_eq!(journal_bytes(&profile), before);
    assert!(matches!(
        terminal.exchange(
            Operation::CheckBindings {
                project: folder.to_str().expect("test path").into(),
                environment: None,
            },
            cx
        ),
        Outcome::Failure(Code::MissingBinding)
    ));

    // Past 500 ms the same click adds the project and reads its template.
    cx.background_executor.advance_clock(Duration::from_millis(300));
    assert!(!shown("project-request-add-guarded-0", cx) && shown("project-request-add-0", cx));
    click_at_once("project-request-add-0", cx);
    assert!(!shown("project-request-0", cx));
    assert!(shown("project-path", cx) && shown("alias-state-sample-not-bound", cx));
    assert_ne!(journal_bytes(&profile), before);

    // A new card starts its own guard. Not now answers at once.
    let absent = root.join("absent-project");
    assert!(matches!(
        terminal.exchange(show(&absent, None), cx),
        Outcome::Success(ResultBody::Shown)
    ));
    wait_for("project-request-0", cx);
    assert!(shown("project-request-add-guarded-0", cx));
    click_at_once("project-request-add-0", cx);
    assert!(shown("project-request-0", cx));
    click_at_once("project-request-decline-0", cx);
    assert!(!shown("project-request-0", cx));
    click("access-disable", cx);
}

#[gpui::test]
fn a_new_request_is_announced_once_with_fixed_text_and_the_window_is_left_alone(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        cx,
        ..
    } = desk(None, cx);
    let asked = root.join("announced-project");
    let ipc = profile.join("ipc");
    // The test platform records notifications instead of posting them.
    cx.update(|_, cx| cx.set_app_identity("dev.oxidevault.test", "OxideVault"));
    click("access-enable", cx);
    cx.background_executor.advance_clock(Duration::from_secs(2));
    draw(cx);
    assert!(cx.shown_system_notifications().is_empty(), "nothing waits yet");

    // The first pair request is announced once, however long it waits.
    click("access-pair-label", cx);
    cx.simulate_input("Synthetic announced terminal");
    click("access-pair-terminal", cx);
    let first = Peer::open(&ipc);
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
    assert!(
        cx.shown_system_notifications().is_empty(),
        "a code alone asks for nothing"
    );
    let shown_code = code.clone();
    first.send(Operation::PairConfirm { code });
    wait_for("access-allow", cx);
    assert_eq!(cx.shown_system_notifications().len(), 1);
    for _ in 0..30 {
        cx.background_executor.advance_clock(Duration::from_millis(100));
        draw(cx);
    }
    assert_eq!(cx.shown_system_notifications().len(), 1, "later ticks stay silent");
    click("access-allow", cx);
    let Outcome::Success(ResultBody::Paired { bearer }) = first.next(cx) else {
        panic!("expected enrolled terminal")
    };
    // Answering the last waiting request withdraws the notification.
    cx.background_executor.advance_clock(Duration::from_millis(200));
    draw(cx);
    assert_eq!(cx.dismissed_system_notifications().len(), 1);
    drop(first);
    let terminal = Peer::open(&ipc);
    assert!(matches!(
        terminal.exchange(
            Operation::Authenticate {
                role: Role::Terminal,
                bearer: Bearer::new(bearer.expose().to_owned()).expect("synthetic enrollment"),
                build: "synthetic-build".into(),
            },
            cx
        ),
        Outcome::Success(ResultBody::Session { .. })
    ));

    // A project request is announced too, also with the screen closed.
    click("access-back", cx);
    assert!(!shown("local-access-panel", cx));
    assert!(matches!(
        terminal.exchange(show(&asked, Some("staging")), cx),
        Outcome::Success(ResultBody::Shown)
    ));
    cx.background_executor.advance_clock(Duration::from_millis(300));
    draw(cx);
    assert_eq!(cx.shown_system_notifications().len(), 2);
    // The window was not opened onto the request: the vault is still in front.
    assert!(!shown("local-access-panel", cx) && !shown("project-request-0", cx));
    cx.background_executor.advance_clock(Duration::from_secs(3));
    draw(cx);
    assert_eq!(cx.shown_system_notifications().len(), 2);

    // The text is fixed. It names no folder, environment, client, code or alias.
    for notification in cx.shown_system_notifications() {
        assert_eq!(notification.title.as_ref(), "OxideVault");
        assert_eq!(notification.body.as_ref(), "A local access request is waiting.");
        assert!(notification.actions.is_empty());
        let text = format!("{} {} {}", notification.tag, notification.title, notification.body);
        for private in ["announced", "staging", "Synthetic", shown_code.as_str()] {
            assert!(!text.contains(private), "the notification names {private}");
        }
    }
    cx.dispatch_action(actions::LocalAccess);
    click("project-request-decline-0", cx);
    click("access-disable", cx);
}

// ---- Phase 7.3: the restructured screen -------------------------------------------------

/// The text a labelled fact of the screen was drawn with in the last frame.
fn text(app: &Entity<OxideVault>, selector: &str, cx: &mut VisualTestContext) -> Option<String> {
    draw(cx);
    app.read_with(cx, |app, cx| app.access_text(selector, cx))
}

/// The guide as drawn: its track and `(title, state)` for each step.
fn guide(app: &Entity<OxideVault>, cx: &mut VisualTestContext) -> Option<(String, Vec<(String, String)>)> {
    draw(cx);
    app.read_with(cx, OxideVault::access_guide)
}

fn steps(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(title, state)| ((*title).to_owned(), (*state).to_owned()))
        .collect()
}

/// Every control that can be disabled states a reason exactly while it is disabled.
fn assert_disabled_controls_state_their_reasons(app: &Entity<OxideVault>, cx: &mut VisualTestContext) -> usize {
    draw(cx);
    let gates = app.read_with(cx, OxideVault::access_gates);
    for (name, disabled, reason) in &gates {
        assert_eq!(*disabled, !reason.is_empty(), "{name}");
        if *disabled {
            assert!(
                shown(named(format!("{name}-reason")), cx),
                "{name} is disabled and its reason is not on screen"
            );
        }
    }
    gates.iter().filter(|(_, disabled, _)| *disabled).count()
}

/// Pair a client as `role` with its own label and return its pair token.
fn pair_labelled(ipc: &Path, role: Role, label: &str, cx: &mut VisualTestContext) -> String {
    click(
        if role == Role::Browser {
            "access-pair-browser"
        } else {
            "access-pair-terminal"
        },
        cx,
    );
    let first = Peer::open(ipc);
    let Outcome::Success(ResultBody::PairCode { code }) = first.exchange(
        Operation::PairBegin {
            pairing_use: None,
            role,
            label: Some(label.to_owned()),
        },
        cx,
    ) else {
        panic!("expected comparison code")
    };
    first.send(Operation::PairConfirm { code });
    wait_for("access-allow", cx);
    assert!(!shown("access-allow-for", cx), "a pairing card never offers a time");
    click("access-allow", cx);
    let Outcome::Success(ResultBody::Paired { bearer }) = first.next(cx) else {
        panic!("expected an enrolled client")
    };
    bearer.expose().to_owned()
}

#[gpui::test]
fn turning_local_access_back_on_requires_an_explicit_choice(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    let ipc = profile.join("ipc");
    assert!(!ipc.exists());
    click("access-enable", cx);
    let bearer = pair_labelled(&ipc, Role::Terminal, "synthetic-terminal", cx);
    click("access-disable", cx);
    click("access-back", cx);
    cx.dispatch_action(actions::Lock);
    cx.run_until_parked();
    assert!(app.read_with(cx, |app, _| app.session().is_none()));
    cx.simulate_input("ov-fixture-password");
    cx.simulate_keystrokes("enter");
    wait_for("enable-paired-local-access", cx);
    assert!(shown("enable-paired-local-access", cx));
    cx.background_executor.advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(
        transport::connect(&ipc).is_err(),
        "the prompt has no listening endpoint"
    );
    click("enable-paired-local-access", cx);
    let peer = Peer::open(&ipc);
    assert!(matches!(
        peer.exchange(
            Operation::Authenticate {
                role: Role::Terminal,
                bearer: Bearer::new(bearer).expect("synthetic bearer"),
                build: "synthetic-build".into(),
            },
            cx
        ),
        Outcome::Success(ResultBody::Session { .. })
    ));
    assert!(!shown("enable-paired-local-access", cx));
    drop(app);
}

// @see docs/specs/300-local-access/spec.md [FR-4]
// @see docs/specs/300-local-access/design.md [DES-STATUS]
/// The home screen with a real grant, the client's own label
/// and the three grant kinds in the activity filter.
#[gpui::test]
fn the_home_screen_lists_a_real_grant_the_clients_own_label_and_the_grant_history_kinds(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        app,
        session,
        cx,
        ..
    } = desk(None, cx);
    let folder = project(
        &root,
        "grant-project",
        &[(".env.oxidevault", "DB_PASSWORD={{db_password}}\n")],
    );
    let ipc = profile.join("ipc");
    click("access-enable", cx);
    assert_eq!(text(&app, "access-count-grants", cx).as_deref(), Some("0 grants"));
    assert_eq!(
        text(&app, "access-grants-title", cx).as_deref(),
        Some("Active grants (0)")
    );
    assert!(shown("access-grants-empty", cx) && shown("access-waiting-empty", cx));
    add_project(&folder, None, cx);
    bind("db_password", "Synthetic database", "Password", cx);
    let token = pair_labelled(&ipc, Role::Terminal, "build-agent", cx);
    let terminal = authenticated(&ipc, &token, cx);
    terminal.send(Operation::Launch {
        masking: oxidevault_access::protocol::Masking::Off,
        project: folder.to_str().expect("test path").into(),
        environment: None,
        executable: "/bin/echo".into(),
        argv: vec!["synthetic-argument".into()],
    });
    wait_for("access-allow", cx);
    // The card is the waiting area's content and the area counts it.
    assert_eq!(
        text(&app, "access-waiting-title", cx).as_deref(),
        Some("Waiting for you (1)")
    );
    assert_eq!(text(&app, "access-count-waiting", cx).as_deref(), Some("1 request"));
    // The card's own controls: Allow for…, 15 minutes, then the confirming action.
    allow_for("access-lifetime-15m", false, cx);
    assert!(matches!(
        terminal.next(cx),
        Outcome::Success(ResultBody::Released { .. })
    ));
    draw(cx);

    // The grant is listed above the tabs with its grant details.
    assert_eq!(
        text(&app, "access-grants-title", cx).as_deref(),
        Some("Active grants (1)")
    );
    assert_eq!(text(&app, "access-count-grants", cx).as_deref(), Some("1 grant"));
    // The folder is the whole path (or home-relative), never the base name alone.
    assert!(
        text(&app, "grant-project-0", cx).is_some_and(|path| path.ends_with("/grant-project") && path.len() > 14),
        "{:?}",
        text(&app, "grant-project-0", cx)
    );
    assert_eq!(text(&app, "grant-environment-0", cx).as_deref(), Some("default"));
    assert_eq!(
        text(&app, "grant-program-0", cx).as_deref(),
        Some("/bin/echo \"synthetic-argument\"")
    );
    assert_eq!(text(&app, "grant-uses-0", cx).as_deref(), Some("1 of 100"));
    assert!(text(&app, "grant-until-0", cx).is_some_and(|until| until.starts_with("until ")));
    assert!(!shown("access-grants-empty", cx));
    for tab in TABS {
        click(tab, cx);
        let (grants, tabs) = (
            cx.debug_bounds("grant-project-0").expect("grant row"),
            cx.debug_bounds(tab).expect("tab"),
        );
        assert!(grants.origin.y < tabs.origin.y, "{tab}");
    }

    // Clients: a table that shows the client's own label next to the desktop's.
    click("access-tab-clients", cx);
    assert!(shown("client-row-0", cx));
    assert_eq!(text(&app, "client-label-0", cx).as_deref(), Some("build-agent"));
    assert!(text(&app, "client-name-0", cx).is_some_and(|name| !name.is_empty() && name != "build-agent"));
    assert_eq!(text(&app, "access-count-clients", cx).as_deref(), Some("1 client"));
    // The last request of the pair is its run, from the history.
    let last = text(&app, "client-last-0", cx);
    assert!(last.as_deref().is_some_and(|last| last.ends_with(" UTC")), "{last:?}");

    // Activity: the filter lists the three grant kinds and each of them filters.
    click("access-tab-activity", cx);
    for kind in ["grant_created", "grant_used", "grant_ended"] {
        assert!(shown(named(format!("activity-filter-{kind}")), cx), "{kind}");
    }
    click("activity-filter-grant_created", cx);
    assert!(shown("activity-row-0", cx) && !shown("activity-empty", cx));
    assert!(!shown("activity-row-1", cx), "one grant was created");
    click("activity-filter-grant_ended", cx);
    assert!(shown("activity-empty", cx), "the grant has not ended");
    click("activity-filter-all", cx);

    let entry = |title: &str, cx: &mut VisualTestContext| {
        session.read_with(cx, |session, _| {
            session
                .results
                .iter()
                .find(|entry| entry.title == title)
                .expect("synthetic entry")
                .id
        })
    };
    let other = entry("Synthetic service", cx);
    edit(&session, other, |edit| edit.title = "Different service".into(), cx);
    assert_eq!(text(&app, "access-count-grants", cx).as_deref(), Some("1 grant"));
    let covered = entry("Synthetic database", cx);
    edit(&session, covered, |edit| edit.title = "Renamed database".into(), cx);
    assert_eq!(text(&app, "access-count-grants", cx).as_deref(), Some("0 grants"));
    let (message, _) = app
        .read_with(cx, OxideVault::access_notice)
        .expect("approval ended notice");
    assert!(
        message.contains("grant-project") && message.contains("was changed"),
        "{message}"
    );
    assert!(!message.contains(MARKER));
    assert!(
        shown("access-notice-failed", cx),
        "the notice is visible without another request"
    );
    click("access-tab-projects", cx);
    assert!(shown("access-grants-empty", cx));
    assert_eq!(
        text(&app, "access-grants-title", cx).as_deref(),
        Some("Active grants (0)")
    );
    click("access-disable", cx);
}

// @see docs/specs/300-local-access/spec.md [FR-4]
// @see docs/specs/300-local-access/design.md [DES-STATUS]
/// Each step's state comes from what is recorded, and the two wrong states of the
/// hands-on run do not return: pairing as to do with a bound project, and a project as to do
/// after a browser-only setup. This is the terminal track.
#[gpui::test]
fn the_terminal_track_marks_each_step_from_pairs_projects_and_bindings(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    let folder = project(
        &root,
        "track-project",
        &[(".env.oxidevault", "DB_PASSWORD={{db_password}}\n")],
    );
    click("access-enable", cx);
    assert_eq!(
        guide(&app, cx),
        Some((
            "terminal".to_owned(),
            steps(&[
                ("Turn on", "done"),
                ("Pair a terminal", "now"),
                ("Add a project", "todo"),
                ("Bind an alias", "todo"),
                ("Try it", "todo"),
            ])
        ))
    );
    for part in [
        "guide-step-1-done",
        "guide-step-2-now",
        "guide-step-3-todo",
        "guide-step-5-todo",
    ] {
        assert!(shown(part, cx), "{part}");
    }
    // The title of each step is on screen as its own text.
    assert_eq!(text(&app, "guide-step-2-title", cx).as_deref(), Some("Pair a terminal"));
    assert_eq!(text(&app, "guide-track", cx).as_deref(), Some("terminal"));

    // A project is added and bound from the desktop and nothing is paired yet. Pairing is
    // the thing to do now. It is never marked as to do behind steps that are done.
    add_project(&folder, None, cx);
    bind("db_password", "Synthetic database", "Password", cx);
    assert_eq!(
        guide(&app, cx).expect("guide").1,
        steps(&[
            ("Turn on", "done"),
            ("Pair a terminal", "now"),
            ("Add a project", "todo"),
            ("Bind an alias", "todo"),
            ("Try it", "todo"),
        ])
    );
    assert!(!shown("guide-step-2-todo", cx) && shown("guide-step-2-now", cx) && shown("guide-step-4-todo", cx));

    // Pairing is recorded: the step is done and Try it is next, with its command.
    pair_labelled(&profile.join("ipc"), Role::Terminal, "track-terminal", cx);
    assert_eq!(
        guide(&app, cx).expect("guide").1,
        steps(&[
            ("Turn on", "done"),
            ("Pair a terminal", "done"),
            ("Add a project", "done"),
            ("Bind an alias", "done"),
            ("Try it", "now"),
        ])
    );
    assert!(shown("guide-step-2-done", cx) && shown("guide-run-line", cx) && shown("copy-guide-run", cx));
    assert_eq!(
        text(&app, "guide-run-line", cx).as_deref(),
        Some("oxidevault-cli run -- /bin/pwd")
    );
    // The pairing controls moved to the Clients tab with the first pair.
    assert!(!shown("access-pair-terminal", cx));
    click("access-tab-clients", cx);
    assert!(shown("access-pair-terminal", cx));
    // Not yet complete, so the guide is still there without being asked for.
    assert!(shown("access-guide", cx) && !shown("access-guide-show", cx));
    click("access-disable", cx);
}

// @see docs/specs/300-local-access/spec.md [FR-4]
// @see docs/specs/300-local-access/design.md [DES-STATUS]
/// The browser track never shows a project step, and a browser-only setup never
/// marks one as to do.
#[gpui::test]
fn a_browser_only_setup_shows_the_browser_track_and_no_project_step(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    click("access-enable", cx);
    // Registration needs a browser folder and the helper below the temporary profile.
    let home = profile.join("home");
    fs::create_dir_all(home.join("Library/Application Support/Google/Chrome")).expect("browser folder");
    let helper = profile.join("oxidevault-native-host");
    fs::write(&helper, b"synthetic").expect("synthetic helper");
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).expect("helper mode");
    click("access-tab-browser", cx);
    click("browser-register-chrome", cx);
    wait_for("browser-state-chrome-registered", cx);
    // Registered, not paired: the browser track is the one that was started.
    let (track, now) = guide(&app, cx).expect("guide");
    assert_eq!(track, "browser");
    assert_eq!(
        now,
        steps(&[
            ("Turn on", "done"),
            ("Register the browser", "done"),
            ("Pair the browser", "now"),
            ("Try it", "todo"),
        ])
    );
    assert!(now.iter().all(|(title, _)| !title.to_lowercase().contains("project")));
    assert!(!shown("guide-step-5-todo", cx) && !shown("guide-step-5-now", cx));

    pair_labelled(&profile.join("ipc"), Role::Browser, "synthetic-chrome", cx);
    assert_eq!(
        guide(&app, cx).expect("guide").1,
        steps(&[
            ("Turn on", "done"),
            ("Register the browser", "done"),
            ("Pair the browser", "done"),
            ("Try it", "now"),
        ])
    );
    for part in ["guide-step-3-done", "guide-step-4-now", "guide-next"] {
        assert!(shown(part, cx), "{part}");
    }
    // The other track is a choice, and shows its own steps when chosen.
    click("guide-track-terminal", cx);
    let (track, other) = guide(&app, cx).expect("guide");
    assert_eq!(track, "terminal");
    assert_eq!(other.len(), 5);
    click("guide-track-browser", cx);
    assert_eq!(guide(&app, cx).expect("guide").0, "browser");
    click("access-disable", cx);
}

// @see docs/specs/310-project-bindings/spec.md [FR-2]
// @see docs/specs/310-project-bindings/design.md [DES-ADD]
/// **Add project folder** takes several folders in turn, each confirmed
/// before its template is read.
#[gpui::test]
fn add_project_folder_adds_several_folders_in_turn_and_reads_each_template_only_after_it_is_confirmed(
    cx: &mut TestAppContext,
) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    let first = project(
        &root,
        "first-project",
        &[(".env.oxidevault", "FIRST_KEY={{first_alias}}\n")],
    );
    let second = project(
        &root,
        "second-project",
        &[(".env.oxidevault", "SECOND_KEY={{second_alias}}\n")],
    );
    let third = project(
        &root,
        "third-project",
        &[(".env.oxidevault", "THIRD_KEY={{third_alias}}\n")],
    );
    click("access-enable", cx);
    let before = journal(&profile);

    // The picker returns two folders at once. Neither template can be opened now: the
    // first is unreadable and the second is replaced after the pick.
    let unreadable = first.join(".env.oxidevault");
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).expect("hide the template");
    access_flow::pick_folders(&[&first, &second], None, cx);
    assert!(shown("access-add-card", cx), "the first folder waits for a decision");
    assert_eq!(
        text(&app, "access-waiting-title", cx).as_deref(),
        Some("Waiting for you (1)")
    );
    assert_eq!(
        text(&app, "access-add-folder", cx),
        Some(format!("Folder: {}", first.display()))
    );
    assert_eq!(
        text(&app, "access-add-queued", cx).as_deref(),
        Some("1 more folder waits after this one.")
    );
    assert!(shown("projects-empty", cx), "nothing was added by choosing it");
    assert!(
        !shown("access-notice-failed", cx),
        "an unreadable template was not touched"
    );
    assert_eq!(journal(&profile), before, "nothing was recorded before a confirmation");
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o600)).expect("restore the template");
    fs::write(
        second.join(".env.oxidevault"),
        "SECOND_KEY={{second_alias}}\nLATE_KEY={{late_alias}}\n",
    )
    .expect("edit after the pick");

    // Confirm the first. Its alias list opens, and the second folder still waits above it.
    click("access-add-confirm", cx);
    assert!(shown("alias-state-first_alias-not-bound", cx));
    assert!(shown("access-add-card", cx), "the next folder waits on the same screen");
    assert_eq!(
        text(&app, "access-add-folder", cx),
        Some(format!("Folder: {}", second.display()))
    );
    assert!(!shown("access-add-queued", cx));
    // Confirm the second: it is read now, so the edit made after the pick is in it.
    click("access-add-confirm", cx);
    assert!(
        shown("alias-state-late_alias-not-bound", cx),
        "read after the confirmation"
    );
    assert!(!shown("access-add-card", cx));
    click("project-back", cx);
    assert!(shown("project-row-0", cx) && shown("project-row-1", cx));
    assert_eq!(text(&app, "access-count-projects", cx).as_deref(), Some("2 projects"));

    // A folder that is not wanted is skipped. Its template, invalid, is never read.
    fs::write(third.join(".env.oxidevault"), "not a template line\n").expect("invalid template");
    access_flow::pick_folders(&[&third], None, cx);
    assert!(shown("access-add-card", cx));
    click("access-add-cancel", cx);
    assert!(!shown("access-add-card", cx) && !shown("project-row-2", cx));
    let (notice, failed) = notice(&app, cx);
    assert!(!failed && notice.starts_with("Skipped "), "{notice}");
    assert!(notice.contains("Nothing was read from the folder."));
    // Escape also leaves a waiting folder without adding it.
    access_flow::pick_folders(&[&third], None, cx);
    assert!(shown("access-add-card", cx));
    cx.simulate_keystrokes("escape");
    assert!(!shown("access-add-card", cx) && shown("local-access-panel", cx));
    click("access-disable", cx);
}

// @see docs/specs/310-project-bindings/spec.md [FR-2]
// @see docs/specs/310-project-bindings/design.md [DES-ADD]
/// A project by folder name, the home-relative path beneath, the whole path as the
/// tooltip. Control and bidirectional characters stay escaped.
#[gpui::test]
fn a_project_is_shown_by_folder_name_with_its_home_relative_path_and_hostile_paths_stay_escaped(
    cx: &mut TestAppContext,
) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    click("access-enable", cx);
    // The screen's home folder is `<profile>/home`. The profile is made by turning access on.
    let work = profile.join("home/work");
    fs::create_dir_all(&work).expect("home folder");
    let folder = project(
        &work,
        "shop-api",
        &[(".env.oxidevault", "DB_PASSWORD={{db_password}}\n")],
    );
    let outside = project(&root, "billing-jobs", &[(".env.oxidevault", "A={{sample}}\n")]);
    add_project(&folder, None, cx);
    click("project-back", cx);
    add_project(&outside, None, cx);
    click("project-back", cx);
    // Rows are sorted by path: `billing-jobs` sits outside the home folder.
    assert_eq!(text(&app, "project-name-0", cx).as_deref(), Some("billing-jobs"));
    assert_eq!(
        text(&app, "project-relative-0", cx),
        Some(outside.display().to_string()),
        "outside the home folder the whole path is shown"
    );
    assert_eq!(text(&app, "project-name-1", cx).as_deref(), Some("shop-api"));
    assert_eq!(text(&app, "project-relative-1", cx).as_deref(), Some("~/work/shop-api"));
    assert_eq!(text(&app, "project-tooltip-1", cx), Some(folder.display().to_string()));
    // The alias list names the folder, shows the relative path and keeps the whole path as its tooltip.
    click("project-row-1", cx);
    assert_eq!(text(&app, "project-path", cx).as_deref(), Some("shop-api"));
    assert_eq!(text(&app, "project-folder", cx).as_deref(), Some("~/work/shop-api"));
    assert_eq!(text(&app, "project-tooltip", cx), Some(folder.display().to_string()));
    assert_eq!(
        text(&app, "project-breadcrumb", cx).as_deref(),
        Some("Local access › Projects › shop-api")
    );
    click("project-back", cx);

    // A folder name with a line break and a right-to-left mark is shown escaped, and the
    // folder is refused before anything is read from it.
    let hostile = project(&root, "odd\nname\u{202e}rtl", &[(".env.oxidevault", "A={{sample}}\n")]);
    access_flow::pick_folders(&[&hostile], None, cx);
    let shown_folder = text(&app, "access-add-folder", cx).expect("the folder card");
    assert!(
        oxidevault_access::protocol::displayable(&shown_folder),
        "{shown_folder}"
    );
    assert!(
        shown_folder.contains("\\n") && shown_folder.contains("\\u{202e}"),
        "{shown_folder}"
    );
    click("access-add-confirm", cx);
    let (notice, failed) = notice(&app, cx);
    assert!(failed && oxidevault_access::protocol::displayable(&notice), "{notice}");
    assert_eq!(text(&app, "access-count-projects", cx).as_deref(), Some("2 projects"));
    click("access-disable", cx);
}

// @see docs/specs/300-local-access/spec.md [FR-4]
// @see docs/specs/300-local-access/design.md [DES-STATUS]
/// Every empty area names the next step and offers its copy action, and
/// every disabled control states its reason.
#[gpui::test]
fn every_empty_area_names_its_next_step_and_every_disabled_control_states_its_reason(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    let folder = project(
        &root,
        "empty-project",
        &[(".env.oxidevault", "DB_PASSWORD={{db_password}}\n")],
    );
    click("access-enable", cx);
    // No project, no client, no request, no grant.
    for (area, next, copy) in [
        ("access-waiting-next", "oxidevault-cli setup", "copy-waiting"),
        ("access-grants-next", "To make a request, run:", "copy-grants"),
        ("projects-next", "oxidevault-cli setup", "copy-setup"),
    ] {
        let said = text(&app, area, cx).unwrap_or_else(|| panic!("{area} names no next step"));
        assert!(said.contains(next), "{area}: {said}");
        assert!(shown(named(copy.to_owned()), cx), "{area} offers {copy}");
    }
    click("access-tab-clients", cx);
    let said = text(&app, "clients-next", cx).expect("clients next step");
    assert!(
        said.contains("Pair terminal") && said.contains("oxidevault-cli pair"),
        "{said}"
    );
    assert!(shown("copy-clients-pair", cx));
    click("access-tab-browser", cx);
    let said = text(&app, "browsers-next", cx).expect("browsers next step");
    assert!(
        said.contains("Install one") && said.contains("open one once") && said.contains("Not installed"),
        "{said}"
    );
    click("access-tab-activity", cx);
    // Under a filter that matches nothing the next step is to choose All.
    click("activity-filter-fill", cx);
    let said = text(&app, "activity-next", cx).expect("activity next step");
    assert!(said.contains("Choose All"), "{said}");
    click("activity-filter-all", cx);

    // Each copy action places a command and nothing else. The one clipboard writer is the
    // typed constructor, which the module's own test counts.
    for control in ["copy-waiting", "copy-grants"] {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
        click(named(control.to_owned()), cx);
        let copied = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        assert!(allowed_copy(&copied), "{control} copied an unexpected text");
    }

    // Disabled controls: the picker's Save before an entry and a field are chosen.
    click("access-tab-projects", cx);
    assert_eq!(assert_disabled_controls_state_their_reasons(&app, cx), 0);
    add_project(&folder, None, cx);
    click("alias-bind-db_password", cx);
    assert_eq!(assert_disabled_controls_state_their_reasons(&app, cx), 1);
    assert_eq!(
        text(&app, "picker-save-reason", cx).as_deref(),
        Some("Choose an entry first.")
    );
    click("picker-search", cx);
    cx.simulate_input("Synthetic database");
    click("picker-entry-0", cx);
    assert_eq!(
        text(&app, "picker-save-reason", cx).as_deref(),
        Some("Choose one of the entry's fields first.")
    );
    click("picker-field-password", cx);
    assert_eq!(assert_disabled_controls_state_their_reasons(&app, cx), 0);
    assert!(!shown("picker-save-reason", cx), "an enabled control states no reason");
    click("picker-cancel", cx);

    // The approval guard: Allow once is held back for half a second and says why.
    click("access-pair-terminal", cx);
    let peer = Peer::open(&profile.join("ipc"));
    let Outcome::Success(ResultBody::PairCode { code }) = peer.exchange(
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Terminal,
            label: None,
        },
        cx,
    ) else {
        panic!("expected comparison code")
    };
    peer.send(Operation::PairConfirm { code });
    wait_for("access-allow", cx);
    cx.background_executor.advance_clock(Duration::from_millis(100));
    draw(cx);
    assert!(shown("access-allow-guarded", cx));
    assert!(assert_disabled_controls_state_their_reasons(&app, cx) >= 1);
    assert_eq!(
        text(&app, "access-allow-reason", cx).as_deref(),
        Some("Available in a moment, so a stray click cannot approve this request.")
    );
    click("access-allow", cx);
    assert!(matches!(peer.next(cx), Outcome::Success(ResultBody::Paired { .. })));
    click("access-disable", cx);
}

// @see docs/specs/300-local-access/spec.md [FR-4]
// @see docs/specs/300-local-access/design.md [DES-STATUS]
/// A browser that is not installed is listed under a collapsed group.
#[gpui::test]
fn a_browser_that_is_not_installed_is_listed_under_a_collapsed_group(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    click("access-enable", cx);
    click("access-tab-browser", cx);
    // No browser is installed below the temporary profile: the list has nothing to act on, says
    // so, and keeps every browser under one collapsed group.
    assert!(shown("browsers-empty", cx));
    let title = text(&app, "browser-absent-title", cx).expect("group title");
    assert!(title.starts_with("Not installed ("), "{title}");
    assert!(!shown("browser-absent-group", cx) && !shown("browser-row-chrome", cx));
    click("browser-absent-toggle", cx);
    assert!(shown("browser-absent-group", cx) && shown("browser-row-chrome", cx));
    click("browser-absent-toggle", cx);
    assert!(!shown("browser-absent-group", cx), "the group collapses again");

    // A browser that is installed leaves the group and is listed with its actions.
    fs::create_dir_all(profile.join("home/Library/Application Support/Google/Chrome")).expect("browser folder");
    click("access-tab-projects", cx);
    click("access-tab-browser", cx);
    assert!(!shown("browsers-empty", cx));
    assert!(shown("browser-row-chrome", cx) && shown("browser-state-chrome-not-registered", cx));
    assert!(shown("browser-register-chrome", cx));
    assert!(
        !shown("browser-row-chromium", cx),
        "the others stay in the collapsed group"
    );
    let after = text(&app, "browser-absent-title", cx).expect("group title");
    assert_ne!(after, title, "the count follows what is installed");
    click("access-disable", cx);
}

// ---- Phase 7.4: request cards, grants and hints ------------------------------------------

/// A desk with local access on, one terminal paired and one project bound to an entry's password.
struct Ready<'a> {
    desk: Desk<'a>,
    folder: PathBuf,
    token: String,
}

fn ready(cx: &mut TestAppContext) -> Ready<'_> {
    let desk = desk(None, cx);
    let folder = project(
        &desk.root,
        "grant-project",
        &[(".env.oxidevault", "DB_PASSWORD={{db_password}}\n")],
    );
    let ipc = desk.profile.join("ipc");
    click("access-enable", desk.cx);
    add_project(&folder, None, desk.cx);
    bind("db_password", "Synthetic database", "Password", desk.cx);
    let token = pair_labelled(&ipc, Role::Terminal, "build-agent", desk.cx);
    Ready { desk, folder, token }
}

fn run(folder: &Path, argument: &str) -> Operation {
    Operation::Launch {
        masking: oxidevault_access::protocol::Masking::Off,
        project: folder.to_str().expect("test path").into(),
        environment: None,
        executable: "/bin/echo".into(),
        argv: vec![argument.into()],
    }
}

/// Ask for `argument` and wait until its card is on screen.
fn ask(ipc: &Path, token: &str, folder: &Path, argument: &str, cx: &mut VisualTestContext) -> Peer {
    let terminal = authenticated(ipc, token, cx);
    terminal.send(run(folder, argument));
    wait_for("access-allow", cx);
    terminal
}

fn assert_released(outcome: &Outcome) {
    assert!(matches!(*outcome, Outcome::Success(ResultBody::Released { .. })));
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// Exercise the run card, **Allow for…**
/// through its controls, the guard, the broker's refusal as a notice, the grant row and **Stop**.
#[gpui::test]
fn allow_for_grants_a_time_through_the_real_controls_and_the_grant_row_stops_it(cx: &mut TestAppContext) {
    let Ready {
        desk:
            Desk {
                _temp,
                _guard,
                root,
                profile,
                app,
                cx,
                ..
            },
        folder,
        token,
    } = ready(cx);
    let ipc = profile.join("ipc");
    let terminal = ask(&ipc, &token, &folder, "synthetic-argument", cx);
    // The run card: a description list, then the key table, with the program, arguments and
    // project whole.
    assert_eq!(text(&app, "approval-program", cx).as_deref(), Some("/bin/echo"));
    assert_eq!(
        text(&app, "approval-arguments", cx).as_deref(),
        Some("\"synthetic-argument\"")
    );
    assert_eq!(
        text(&app, "approval-project", cx),
        Some(folder.display().to_string()),
        "the whole project path"
    );
    assert_eq!(
        text(&app, "approval-value-0", cx).as_deref(),
        Some("DB_PASSWORD receives Password of \u{201c}Synthetic database\u{201d} (alias db_password)")
    );
    assert_eq!(
        text(&app, "approval-source-0", cx).as_deref(),
        Some("Password of \u{201c}Synthetic database\u{201d}")
    );
    for control in ["access-deny", "access-allow-for", "access-allow"] {
        assert!(shown(control, cx), "{control}");
    }
    // Inside the first half second neither allow action answers, in the screen and in the
    // desktop's handler.
    let gates = app.read_with(cx, OxideVault::access_gates);
    for name in ["access-allow", "access-allow-for"] {
        let gate = gates.iter().find(|gate| gate.0 == name).expect("gate");
        assert!(gate.1 && !gate.2.is_empty(), "{name} is held back with a reason");
    }
    let before = journal_bytes(&profile);
    click_at_once("access-allow-for", cx);
    assert!(!shown("access-allow-for-panel", cx));
    app.update_in(cx, |app, window, cx| app.access_send_allow_for(900, false, window, cx));
    draw(cx);
    assert!(app.update(cx, |app, _| app.access_grants()).is_empty());
    assert_eq!(journal_bytes(&profile), before, "the guard wrote nothing");
    assert!(shown("access-pending", cx));

    // Past the guard: the times are listed and none is chosen.
    cx.background_executor.advance_clock(Duration::from_millis(700));
    click("access-allow-for", cx);
    for time in ["15m", "30m", "1h", "4h", "custom"] {
        assert!(shown(named(format!("access-lifetime-{time}")), cx), "{time}");
        assert!(!shown(named(format!("access-lifetime-selected-{time}")), cx), "{time}");
    }
    // The desktop validates as well: a time outside the range reaches its handler and is
    // refused as a notice, and the card keeps waiting.
    app.update_in(cx, |app, window, cx| app.access_send_allow_for(100, false, window, cx));
    let (message, failed) = notice(&app, cx);
    assert!(failed && message.contains("5 minutes to 12 hours"), "{message}");
    assert!(shown("access-pending", cx) && app.update(cx, |app, _| app.access_grants()).is_empty());
    assert_eq!(journal_bytes(&profile), before, "the refusal wrote nothing");

    // 15 minutes is longer than the idle lock, and the box is unticked: the card says so.
    click("access-lifetime-15m", cx);
    let ends = text(&app, "approval-ends-at-lock", cx).expect("the card says the grant ends at lock");
    assert!(ends.contains("ends when the vault locks"), "{ends}");
    assert!(text(&app, "approval-idle-lock", cx).is_some_and(|idle| idle.ends_with("minutes")));
    let keys = text(&app, "access-keep-keys", cx).expect("keys that stay available");
    assert_eq!(keys, "These keys stay available: DB_PASSWORD.");
    click("access-allow-for-confirm", cx);
    let Outcome::Success(ResultBody::Released { release, .. }) = terminal.next(cx) else {
        panic!("the approved request was not released");
    };
    assert!(matches!(release, protocol::Release::Granted { used: 1, .. }));
    assert!(!shown("access-pending", cx));

    // The grant row: every string on it is a name, a time or a count.
    let strings = app.read_with(cx, |app, cx| app.access_texts("grant-", cx));
    let names: Vec<_> = strings.iter().map(|(name, _)| name.as_str()).collect();
    for expected in [
        "grant-project-0",
        "grant-environment-0",
        "grant-program-0",
        "grant-until-0",
        "grant-uses-0",
    ] {
        assert!(names.contains(&expected), "{expected} in {names:?}");
    }
    assert_eq!(text(&app, "grant-uses-0", cx).as_deref(), Some("1 of 100"));
    for (name, value) in &strings {
        assert!(!value.contains(MARKER), "a field value reached {name}");
        assert!(
            !value.contains("DB_PASSWORD") && !value.contains("db_password"),
            "{name}"
        );
    }
    assert!(shown("grant-stop-0", cx));
    click("grant-stop-0", cx);
    assert!(app.update(cx, |app, _| app.access_grants()).is_empty());
    assert!(shown("access-grants-empty", cx) && !shown("grant-project-0", cx));
    let (message, failed) = notice(&app, cx);
    assert!(
        !failed && message.starts_with("Stopped the timed approval"),
        "{message}"
    );
    assert!(journal(&profile).contains("\"reason\":\"stopped\""));
    // The next request asks again.
    drop(terminal);
    let again = ask(&ipc, &token, &folder, "synthetic-argument", cx);
    click_at_once("access-deny", cx);
    assert!(matches!(again.next(cx), Outcome::Failure(Code::Denied)));

    // A project request card never offers a time either.
    let other = project(&root, "other-project", &[(".env.oxidevault", "X={{x}}\n")]);
    let asker = authenticated(&ipc, &token, cx);
    asker.send(show(&other, None));
    wait_for("project-request-0", cx);
    assert!(!shown("access-allow-for", cx) && !shown("access-allow-for-panel", cx));
    click("project-request-decline-0", cx);
    click("access-disable", cx);
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// At eight active grants the timed action is absent with its reason, and
/// the desktop refuses a ninth as a notice.
#[gpui::test]
fn the_timed_action_is_absent_with_its_reason_at_eight_grants(cx: &mut TestAppContext) {
    let Ready {
        desk:
            Desk {
                _temp,
                _guard,
                profile,
                app,
                cx,
                ..
            },
        folder,
        token,
    } = ready(cx);
    let ipc = profile.join("ipc");
    for index in 0..8 {
        let terminal = ask(&ipc, &token, &folder, &format!("synthetic-argument-{index}"), cx);
        assert!(shown("access-allow-for", cx), "grant {index} is offered");
        allow_for("access-lifetime-1h", false, cx);
        assert_released(&terminal.next(cx));
    }
    assert_eq!(app.update(cx, |app, _| app.access_grants()).len(), 8);
    assert_eq!(text(&app, "access-count-grants", cx).as_deref(), Some("8 grants"));
    let ninth = ask(&ipc, &token, &folder, "synthetic-argument-8", cx);
    assert!(!shown("access-allow-for", cx) && !shown("access-allow-for-panel", cx));
    assert!(shown("access-allow", cx) && shown("access-deny", cx));
    let reason = text(&app, "access-allow-for-absent", cx).expect("the reason");
    assert!(
        reason.contains("8 timed approvals") && reason.contains("Allow once"),
        "{reason}"
    );
    // A request that reaches the desktop anyway is refused as a notice, and the card waits.
    cx.background_executor.advance_clock(Duration::from_millis(700));
    app.update_in(cx, |app, window, cx| app.access_send_allow_for(900, false, window, cx));
    let (message, failed) = notice(&app, cx);
    assert!(failed && message.contains("Eight timed approvals"), "{message}");
    assert!(shown("access-pending", cx));
    click("access-deny", cx);
    assert!(matches!(ninth.next(cx), Outcome::Failure(Code::Denied)));
    click("grant-stop-0", cx);
    assert_eq!(app.update(cx, |app, _| app.access_grants()).len(), 7);
    click("access-disable", cx);
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// The lock screen shows the count and **Stop all** and nothing that
/// names a project, program or key. After the unlock the report lists what ran while locked.
#[gpui::test]
fn the_lock_screen_counts_held_grants_and_the_unlock_report_lists_what_ran(cx: &mut TestAppContext) {
    let Ready {
        desk:
            Desk {
                _temp,
                _guard,
                root,
                profile,
                app,
                session,
                cx,
            },
        folder,
        token,
    } = ready(cx);
    let ipc = profile.join("ipc");
    let terminal = ask(&ipc, &token, &folder, "synthetic-kept-argument", cx);
    allow_for("access-lifetime-4h", true, cx);
    assert_released(&terminal.next(cx));
    assert_eq!(
        text(&app, "grant-held-0", cx).as_deref(),
        Some("Keeps working after lock")
    );

    session.update(cx, Session::lock);
    cx.run_until_parked();
    draw(cx);
    assert!(app.read_with(cx, |app, _| app.unlock_view().is_some()));
    assert!(shown("lock-grants", cx) && shown("lock-stop-all", cx));
    let lines = app.read_with(cx, |app, _| app.access_lock_text());
    assert_eq!(lines[0], "1 timed approval is still working while the vault is locked.");
    assert_eq!(lines[1], "Stop all");
    // Nothing on the strip names a project, a program, an argument or a key.
    let root_text = root.display().to_string();
    for line in &lines {
        for secret in [
            root_text.as_str(),
            "grant-project",
            "/bin/echo",
            "synthetic-kept-argument",
            "DB_PASSWORD",
            "db_password",
            "Synthetic database",
            MARKER,
        ] {
            assert!(!line.contains(secret), "the lock strip names {secret}");
        }
    }

    // The held grant serves its exact plan while locked. Its use is reported at unlock.
    let held = authenticated(&ipc, &token, cx);
    held.send(run(&folder, "synthetic-kept-argument"));
    assert_released(&held.next(cx));
    held.send(Operation::LaunchAck { request: "r1".into() });
    assert!(matches!(held.next(cx), Outcome::Success(ResultBody::Authenticated)));
    assert!(!shown("report", cx), "nothing is reported while locked");
    cx.simulate_input("ov-fixture-password");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx);
    assert!(app.read_with(cx, |app, _| app.session().is_some()));
    assert!(shown("report", cx) && shown("report-command-0", cx) && !shown("lock-grants", cx));
    let report = app.read_with(cx, |app, _| app.access_report_text());
    for expected in [
        "What ran while the vault was locked",
        "/bin/echo \"synthetic-kept-argument\"",
        "1 time",
    ] {
        assert!(report.iter().any(|line| line == expected), "{expected} in {report:?}");
    }
    for line in &report {
        assert!(!line.contains(MARKER), "a field value reached the report");
    }
    assert!(report.iter().any(|line| line.ends_with(" UTC")), "times are shown");
    click("report-dismiss", cx);
    assert!(!shown("report", cx));
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// **Stop all** on the lock screen needs no password and ends every grant.
#[gpui::test]
fn stop_all_on_the_lock_screen_needs_no_password_and_closes_the_endpoint(cx: &mut TestAppContext) {
    let Ready {
        desk:
            Desk {
                _temp,
                _guard,
                profile,
                app,
                session,
                cx,
                ..
            },
        folder,
        token,
    } = ready(cx);
    let ipc = profile.join("ipc");
    for (index, keep) in [true, true].into_iter().enumerate() {
        let terminal = ask(&ipc, &token, &folder, &format!("synthetic-argument-{index}"), cx);
        allow_for("access-lifetime-4h", keep, cx);
        assert_released(&terminal.next(cx));
    }
    session.update(cx, Session::lock);
    cx.run_until_parked();
    draw(cx);
    let lines = app.read_with(cx, |app, _| app.access_lock_text());
    assert_eq!(
        lines[0],
        "2 timed approvals are still working while the vault is locked."
    );
    assert!(app.read_with(cx, |app, _| app.access_serving_locked()));
    click("lock-stop-all", cx);
    assert!(
        app.read_with(cx, |app, _| app.unlock_view().is_some()),
        "still locked: no password was needed"
    );
    assert!(app.update(cx, |app, _| app.access_grants()).is_empty());
    assert!(!shown("lock-grants", cx));
    assert!(!app.read_with(cx, |app, _| app.access_serving_locked()));
    assert!(transport::connect(&ipc).is_err(), "the endpoint is closed");
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// **Pause project** and **Pause** through their controls.
#[gpui::test]
fn pause_project_and_pause_refuse_requests_end_grants_and_resume_restores_them(cx: &mut TestAppContext) {
    let Ready {
        desk:
            Desk {
                _temp,
                _guard,
                root,
                profile,
                app,
                cx,
                ..
            },
        folder,
        token,
    } = ready(cx);
    let ipc = profile.join("ipc");
    // A second project with the same alias, bound to the same entry.
    let second = project(
        &root,
        "other-grant-project",
        &[(".env.oxidevault", "DB_PASSWORD={{db_password}}\n")],
    );
    click("project-back", cx);
    add_project(&second, None, cx);
    bind("db_password", "Synthetic database", "Password", cx);
    click("project-back", cx);
    // One grant in each project. The cards wait their turn, so each is answered before the next.
    let first = ask(&ipc, &token, &folder, "synthetic-first", cx);
    allow_for("access-lifetime-1h", false, cx);
    assert_released(&first.next(cx));
    let other = ask(&ipc, &token, &second, "synthetic-second", cx);
    allow_for("access-lifetime-1h", false, cx);
    assert_released(&other.next(cx));
    drop((first, other));
    assert_eq!(app.update(cx, |app, _| app.access_grants()).len(), 2);
    assert!(shown("project-pause-0", cx) && shown("project-pause-1", cx));
    assert!(!shown("project-paused-0", cx) && !shown("project-resume-0", cx));

    // Pause project on the first row: its grant ends, its requests are refused, the other
    // project is untouched.
    click("project-pause-0", cx);
    assert!(shown("project-paused-0", cx) && shown("project-resume-0", cx) && !shown("project-pause-0", cx));
    assert_eq!(text(&app, "project-paused-0", cx).as_deref(), Some("Paused"));
    assert!(!shown("project-paused-1", cx) && shown("project-pause-1", cx));
    assert_eq!(app.update(cx, |app, _| app.access_grants()).len(), 1);
    assert!(journal(&profile).contains("\"reason\":\"paused\""));
    let refused = authenticated(&ipc, &token, cx);
    refused.send(run(&folder, "synthetic-third"));
    assert!(matches!(refused.next(cx), Outcome::Failure(Code::Suspended)));
    assert!(!shown("access-pending", cx), "a paused project raises no card");
    let unaffected = ask(&ipc, &token, &second, "synthetic-fourth", cx);
    click("access-deny", cx);
    assert!(matches!(unaffected.next(cx), Outcome::Failure(Code::Denied)));

    // Resume project: the project asks again.
    click("project-resume-0", cx);
    assert!(shown("project-pause-0", cx) && !shown("project-paused-0", cx));
    let asks = ask(&ipc, &token, &folder, "synthetic-fifth", cx);
    click("access-deny", cx);
    assert!(matches!(asks.next(cx), Outcome::Failure(Code::Denied)));

    // Pause on the header: every grant ends and every request is refused, in a paused state.
    drop((refused, unaffected, asks));
    assert!(shown("access-pause", cx) && shown("access-status-enabled", cx));
    click("access-pause", cx);
    assert!(shown("access-status-paused", cx) && shown("access-resume", cx));
    assert_eq!(
        text(&app, "access-status-paused", cx).as_deref(),
        Some("Paused for this vault")
    );
    assert!(!shown("access-pause", cx) && !shown("access-status-enabled", cx));
    assert!(app.update(cx, |app, _| app.access_grants()).is_empty());
    let refused = authenticated(&ipc, &token, cx);
    refused.send(run(&second, "synthetic-sixth"));
    assert!(matches!(refused.next(cx), Outcome::Failure(Code::Suspended)));
    click("access-resume", cx);
    assert!(shown("access-status-enabled", cx) && shown("access-pause", cx) && !shown("access-resume", cx));
    let back = ask(&ipc, &token, &second, "synthetic-seventh", cx);
    click("access-deny", cx);
    assert!(matches!(back.next(cx), Outcome::Failure(Code::Denied)));
    click("access-disable", cx);
}

/// Two projects that both name `mail_token`, the first already bound to an entry's password.
fn two_projects_with_one_alias(root: &Path, cx: &mut VisualTestContext) -> (PathBuf, PathBuf) {
    let template = [(".env.oxidevault", "MAIL_TOKEN={{mail_token}}\n")];
    let (first, second) = (
        project(root, "billing-jobs", &template),
        project(root, "shop-api", &template),
    );
    click("access-enable", cx);
    add_project(&first, None, cx);
    bind("mail_token", "Synthetic service", "Password", cx);
    click("project-back", cx);
    add_project(&second, None, cx);
    (first, second)
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
/// The bind panel has three labelled steps and a summary, and a binding of
/// the same alias in another project is only suggested: the journal is unchanged until Save.
#[gpui::test]
fn a_suggestion_from_another_project_is_offered_and_nothing_is_saved_until_save(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        profile,
        app,
        cx,
        ..
    } = desk(None, cx);
    two_projects_with_one_alias(&root, cx);
    click("alias-bind-mail_token", cx);
    for (step, label) in [("entry", "1 Entry"), ("field", "2 Field"), ("use", "3 Use")] {
        assert_eq!(text(&app, &format!("picker-step-{step}"), cx).as_deref(), Some(label));
    }
    assert_eq!(
        text(&app, "picker-summary", cx).as_deref(),
        Some("Choose an entry and one of its fields to see what MAIL_TOKEN will receive.")
    );
    assert_eq!(
        text(&app, "picker-suggestion", cx).as_deref(),
        Some("Suggested: \u{201c}Synthetic service\u{201d} (Password) is bound to mail_token in billing-jobs.")
    );
    let before = journal_bytes(&profile);
    click("picker-suggestion-use", cx);
    assert_eq!(journal_bytes(&profile), before, "using the suggestion saved nothing");
    assert!(shown("picker-chosen-entry", cx) && shown("picker-field-selected-password", cx));
    assert_eq!(
        text(&app, "picker-summary", cx).as_deref(),
        Some("MAIL_TOKEN will receive Password of \u{201c}Synthetic service\u{201d}.")
    );
    assert_eq!(text(&app, "picker-step-use", cx).as_deref(), Some("3 Use"));
    assert!(shown("picker-purpose-selected-run", cx));
    // Cancelling leaves the journal alone, and the suggestion is still there for the next time.
    click("picker-cancel", cx);
    assert_eq!(journal_bytes(&profile), before);
    assert!(shown("alias-state-mail_token-not-bound", cx));
    click("alias-bind-mail_token", cx);
    assert!(shown("picker-suggestion", cx));
    click("picker-suggestion-use", cx);
    click("picker-save", cx);
    assert_ne!(journal_bytes(&profile), before, "Save wrote the binding");
    assert!(shown("alias-state-mail_token-ready", cx));
    click("access-disable", cx);
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
/// An entry's detail view lists where it is used, and deleting or moving it
/// warns first, naming the number of bindings. The existing flow continues only on confirmation.
#[gpui::test]
fn a_bound_entry_lists_its_projects_and_warns_before_it_is_deleted_or_moved(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        root,
        app,
        session,
        cx,
        ..
    } = desk(None, cx);
    let (_, second) = two_projects_with_one_alias(&root, cx);
    bind("mail_token", "Synthetic service", "UserName", cx);
    click("access-back", cx);
    let (bound, unbound) = session.read_with(cx, |s, _| {
        let id = |title: &str| s.results.iter().find(|entry| entry.title == title).expect("entry").id;
        (id("Synthetic service"), id("Synthetic database"))
    });
    session.update(cx, |s, cx| s.select(Some(bound), cx));
    draw(cx);
    assert!(shown("entry-uses", cx), "the detail view lists the bindings");
    assert!(shown("entry-use-0", cx) && shown("entry-use-1", cx) && !shown("entry-use-2", cx));
    assert_eq!(session.read_with(cx, |s, _| s.uses_of(bound).len()), 2);
    session.update(cx, |s, cx| s.select(Some(unbound), cx));
    draw(cx);
    assert!(!shown("entry-uses", cx), "an entry nothing uses has no such list");
    session.update(cx, |s, cx| s.select(Some(bound), cx));
    // The link opens the local access screen at that project.
    click("entry-use-open-1", cx);
    assert!(shown("project-breadcrumb", cx));
    assert_eq!(
        text(&app, "project-path", cx).as_deref(),
        second.file_name().and_then(|name| name.to_str())
    );
    click("access-back", cx);

    // Delete: the warning names the bindings, cancelling leaves the entry, confirming continues.
    let shell = app.read_with(cx, |app, _| app.shell()).expect("shell");
    let dialogs = shell.read_with(cx, |shell, _| shell.dialogs());
    let accept = |cx: &mut VisualTestContext| {
        draw(cx);
        cx.update(|window, cx| dialogs.update(cx, |dialogs, cx| dialogs.accept(window, cx)));
        draw(cx);
    };
    let present =
        |id: EntryId, cx: &mut VisualTestContext| session.read_with(cx, |s, _| s.results.iter().any(|e| e.id == id));
    session.update(cx, |s, cx| s.delete_entry(bound, cx));
    draw(cx);
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::ConfirmBoundEntry {
            id: bound,
            moving: false
        })
    );
    assert!(
        shown("bound-entry-warning", cx) && present(bound, cx),
        "nothing is deleted before confirming"
    );
    let warning = session.read_with(cx, |s, _| {
        oxidevault_app::session::bound_entry_warning("Synthetic service", &s.uses_of(bound), false)
    });
    assert!(
        warning.contains("2 bindings") && warning.contains("mail_token"),
        "{warning}"
    );
    assert!(!warning.contains(MARKER));
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    draw(cx);
    assert!(
        present(bound, cx) && session.read_with(cx, |s, _| s.undo.is_none()),
        "cancel changes nothing"
    );
    session.update(cx, |s, cx| s.delete_entry(bound, cx));
    accept(cx);
    assert!(!present(bound, cx), "confirming continues the delete");
    assert!(session.read_with(cx, |s, _| s.undo.is_some() && s.prompt.is_none()));
    session.update(cx, |s, cx| s.restore_entry(bound, cx));
    assert!(present(bound, cx));

    // Move: the same warning first, then the group chooser of the existing flow.
    session.update(cx, |s, cx| s.move_entry_prompt(bound, cx));
    draw(cx);
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::ConfirmBoundEntry {
            id: bound,
            moving: true
        })
    );
    assert!(shown("bound-entry-warning", cx));
    accept(cx);
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::MoveEntry { id: bound }),
        "confirming continues to the existing move chooser"
    );
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    // An entry nothing uses is deleted and moved without the warning.
    session.update(cx, |s, cx| s.move_entry_prompt(unbound, cx));
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::MoveEntry { id: unbound })
    );
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    session.update(cx, |s, cx| s.delete_entry(unbound, cx));
    assert!(!present(unbound, cx) && session.read_with(cx, |s, _| s.prompt.is_none()));
}

#[gpui::test]
fn git_host_form_tracks_entry_use_until_removed(cx: &mut TestAppContext) {
    let Desk {
        _temp,
        _guard,
        profile,
        app,
        session,
        cx,
        ..
    } = desk(None, cx);
    click("access-enable", cx);
    click("access-tab-projects", cx);
    click("git-host-add", cx);
    click("git-host-input", cx);
    cx.simulate_input("git.example.test:8443");
    draw(cx);
    click("git-entry-0", cx);
    draw(cx);
    let gates = app.read_with(cx, OxideVault::access_gates);
    let (_, disabled, reason) = gates.iter().find(|(name, _, _)| name == "git-save").expect("save gate");
    assert!(!disabled, "{reason}");
    click("git-save", cx);
    assert!(shown("git-host-state-0-ready", cx));
    session.read_with(cx, |s, _| {
        assert_eq!(s.entry_uses.len(), 1);
        let used = &s.entry_uses[0];
        assert!(used.project.is_none());
        let warning = oxidevault_app::session::bound_entry_warning("Synthetic", &[used], false);
        assert!(warning.contains("Git host git.example.test:8443"));
    });
    click("access-tab-clients", cx);
    let terminal = paired_terminal(&profile.join("ipc"), cx);
    assert_eq!(text(&app, "client-use-0", cx).as_deref(), Some("person"));
    let request = || Operation::GitCredential {
        host: "git.example.test:8443".into(),
        path: Some("team/repo".into()),
    };
    terminal.send(request());
    wait_for("access-allow", cx);
    assert_eq!(text(&app, "approval-use", cx).as_deref(), Some("person"));
    assert!(shown("approval-git-path", cx) && !shown("access-allow-for", cx));
    click("access-allow", cx);
    let Outcome::Success(ResultBody::Credential {
        username: Some(name),
        password,
    }) = terminal.next(cx)
    else {
        panic!("expected one synthetic login");
    };
    assert!(name.expose() == "synthetic-user" && password.expose() == MARKER);
    terminal.send(request());
    wait_for("access-deny", cx);
    click("access-deny", cx);
    assert!(matches!(terminal.next(cx), Outcome::Failure(Code::Denied)));
    click("access-tab-projects", cx);
    click("git-host-remove-0", cx);
    click("access-confirm-ok", cx);
    assert!(!shown("git-host-state-0-ready", cx));
    assert!(session.read_with(cx, |s, _| s.entry_uses.is_empty()));
    click("access-disable", cx);
}
