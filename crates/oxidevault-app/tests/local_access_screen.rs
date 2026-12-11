//! Drive the project-first local access screen through its controls: projects, the binding
//! picker, requests from a paired terminal, clients, browser registration and history.
//! Every vault, folder and profile is synthetic and lives in a temporary directory.
#![cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext, VisualTestContext};
use oxidevault_access::protocol::{self, Bearer, Code, Operation, Outcome, Request, ResultBody, Role};
use oxidevault_access::transport;
use oxidevault_app::app::OxideVault;
use oxidevault_app::session::Session;
use oxidevault_app::{actions, prefs};
use oxidevault_core::{Command, Credentials, CustomField, EntryEdit, EntryId, Outcome as VaultOutcome, VaultService};

#[path = "support/access_flow.rs"]
mod access_flow;
#[path = "support/access_ui.rs"]
mod access_ui;
use access_flow::{add_project, bind, confirm, named, shown};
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
                    let request = Request::new(&format!("r{seq}"), operation)?;
                    protocol::write_request(&mut stream, &request)?;
                    let result = protocol::read_reply(&mut stream)?;
                    assert_eq!(result.id(), request.id());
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

    fn send(&self, operation: Operation) {
        self.requests.send(operation).expect("worker receives operation");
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
    let Outcome::Success(ResultBody::PairCode { code }) =
        first.exchange(Operation::PairBegin { role: Role::Terminal }, cx)
    else {
        panic!("expected comparison code")
    };
    first.send(Operation::PairConfirm { code });
    wait_for("access-allow", cx);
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
                bearer
            },
            cx
        ),
        Outcome::Success(ResultBody::Authenticated)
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
        "guide-step-2-todo",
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
    assert!(shown("guide-step-2-done", cx) && shown("guide-step-3-todo", cx));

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
    assert!(matches!(
        terminal.exchange(
            Operation::CheckBindings {
                project: folder.to_str().expect("test path").into(),
                environment: None,
            },
            cx
        ),
        Outcome::Failure(Code::Denied)
    ));

    // A request the user just dismissed is not shown again when the terminal repeats it.
    // The terminal receives the decision, and no card comes back for half a minute.
    assert!(matches!(
        terminal.exchange(show(&folder, None), cx),
        Outcome::Failure(Code::Denied)
    ));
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
    assert!(!shown("project-request-0", cx) && !shown("access-guide", cx));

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
    let Outcome::Success(ResultBody::PairCode { code }) =
        peer.exchange(Operation::PairBegin { role: Role::Terminal }, cx)
    else {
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
    assert!(!shown("access-confirm", cx) && shown("alias-state-db_password-ready", cx));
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
    let Outcome::Success(ResultBody::PairCode { code }) =
        peer.exchange(Operation::PairBegin { role: Role::Terminal }, cx)
    else {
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
    let Outcome::Success(ResultBody::PairCode { code }) =
        second.exchange(Operation::PairBegin { role: Role::Browser }, cx)
    else {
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

/// A new connection that presents an enrolled terminal's token.
fn authenticated(ipc: &Path, token: &str, cx: &mut VisualTestContext) -> Peer {
    let terminal = Peer::open(ipc);
    assert!(matches!(
        terminal.exchange(
            Operation::Authenticate {
                role: Role::Terminal,
                bearer: Bearer::new(token.to_owned()).expect("synthetic enrollment"),
            },
            cx
        ),
        Outcome::Success(ResultBody::Authenticated)
    ));
    terminal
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

    // Off, then the first-run guide with an empty project list.
    assert!(copy_everything("off", &guarded, &app, cx).is_empty());
    click("access-enable", cx);
    let copied = copy_everything("guide", &guarded, &app, cx);
    assert_eq!(controls(&copied), ["copy-pair", "copy-setup-guide", "copy-setup"]);
    all.extend(copied);

    // A pairing code on screen, then the approval card that repeats it.
    click("access-pair-terminal", cx);
    let first = Peer::open(&ipc);
    let Outcome::Success(ResultBody::PairCode { code }) =
        first.exchange(Operation::PairBegin { role: Role::Terminal }, cx)
    else {
        panic!("expected comparison code")
    };
    codes.push(code.clone());
    assert!(shown("pairing-code", cx));
    assert!(app.read_with(cx, |app, cx| app.displayed_pairing_code_matches(&code, cx)));
    let copied = copy_everything("pairing code shown", &guarded, &app, cx);
    assert_eq!(controls(&copied), ["copy-pair", "copy-setup-guide", "copy-setup"]);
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
    assert!(copy_everything("picker fields", &guarded, &app, cx).is_empty());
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
    let Outcome::Success(ResultBody::PairCode { code }) =
        second.exchange(Operation::PairBegin { role: Role::Browser }, cx)
    else {
        panic!("expected comparison code")
    };
    codes.push(code);
    assert!(shown("pairing-code", cx) && shown("client-row-0", cx));
    let copied = copy_everything("clients", &guarded, &app, cx);
    assert_eq!(controls(&copied), ["copy-pair"]);
    all.extend(copied);
    click("access-tab-browser", cx);
    assert!(copy_everything("browser", &guarded, &app, cx).is_empty());
    click("access-tab-activity", cx);
    assert!(shown("activity-row-0", cx));
    assert!(copy_everything("activity", &guarded, &app, cx).is_empty());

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
        let Outcome::Success(ResultBody::PairCode { code }) =
            peer.exchange(Operation::PairBegin { role: Role::Terminal }, cx)
        else {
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
    let Outcome::Success(ResultBody::PairCode { code }) =
        peer.exchange(Operation::PairBegin { role: Role::Terminal }, cx)
    else {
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
    assert!(shown("access-pending", cx) && shown("guide-step-2-todo", cx));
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

    // A new card starts its own guard. Deny answers at once.
    click("access-tab-clients", cx);
    click("access-pair-terminal", cx);
    let second = Peer::open(&ipc);
    let Outcome::Success(ResultBody::PairCode { code }) =
        second.exchange(Operation::PairBegin { role: Role::Terminal }, cx)
    else {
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
    let Outcome::Success(ResultBody::PairCode { code }) =
        first.exchange(Operation::PairBegin { role: Role::Terminal }, cx)
    else {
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
            },
            cx
        ),
        Outcome::Success(ResultBody::Authenticated)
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
