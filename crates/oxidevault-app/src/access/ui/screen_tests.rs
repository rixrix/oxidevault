//! GPUI tests of the local access screen that need a state the real desktop cannot reach
//! cheaply: a finished setup, a suspended desktop, grants and paths outside the test home.
//! Each drives the real [`Panel`] with a synthetic [`ViewState`] and asserts structure and
//! labels. None compares a screenshot. The tests of the real desktop are in
//! `tests/local_access_screen.rs`.
// @see docs/specs/300-local-access/spec.md [FR-1] [FR-2]
// @see docs/specs/300-local-access/design.md [DES-OVR]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use gpui_component::Root;
use oxidevault_access::protocol::Role;

use super::*;
use crate::access::{ClientRow, GrantRow, HistoryOutcome, ProjectRow};

fn open(state: ViewState, cx: &mut TestAppContext) -> (Entity<Panel>, &mut VisualTestContext) {
    cx.update(gpui_component::init);
    let mut panel = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| Panel::new(state, window, cx));
        panel = Some(view.clone());
        Root::new(view, window, cx)
    });
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(2400.)));
    draw(cx);
    (panel.expect("panel"), cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn shown(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    draw(cx);
    cx.debug_bounds(selector).is_some()
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    draw(cx);
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    draw(cx);
}

fn said(panel: &Entity<Panel>, selector: &str, cx: &VisualTestContext) -> Option<String> {
    panel.read_with(cx, |panel, _| panel.text(selector))
}

fn client(role: Role, label: &str) -> ClientRow {
    ClientRow {
        id: "0123456789abcdef".into(),
        role,
        label: label.into(),
        created: Some("2026-12-10T09:30:00Z".into()),
        client_label: None,
        pause: None,
        pairing_use: None,
        last_request: None,
        record_from: None,
    }
}

fn key(path: &str, environment: Option<&str>) -> ProjectKey {
    ProjectKey {
        path: PathBuf::from(path),
        environment: environment.map(str::to_owned),
    }
}

fn row(path: &str, ready: usize, total: usize) -> ProjectRow {
    ProjectRow {
        project: key(path, None),
        state: ProjectState::Ready,
        ready,
        total,
    }
}

fn history(operation: HistoryOperation, caller: &str) -> HistoryRow {
    HistoryRow {
        time: "2026-12-11T09:30:00Z".into(),
        operation,
        caller: caller.into(),
        project: None,
        client: None,
        scope: "synthetic".into(),
        environment: None,
        outcome: HistoryOutcome::Delivered,
        receipt: Some("received".into()),
    }
}

/// Setup recorded as finished for the terminal track.
fn finished_terminal() -> ViewState {
    ViewState {
        enabled: true,
        clients: vec![client(Role::Terminal, "Synthetic terminal")],
        projects: vec![row("/synthetic/home/work/shop-api", 2, 2)],
        history: vec![history(HistoryOperation::Run, "Synthetic terminal")],
        home: Some(PathBuf::from("/synthetic/home")),
        ..Default::default()
    }
}

// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]
/// The stepper is not shown once a track is complete, and returns only from the explicit
/// **Show setup guide** action.
#[gpui::test]
fn the_setup_guide_is_gone_once_a_track_is_complete_and_returns_only_from_show_setup_guide(cx: &mut TestAppContext) {
    let (panel, cx) = open(finished_terminal(), cx);
    assert!(
        !shown("access-guide", cx),
        "a complete terminal track hides the stepper"
    );
    assert!(panel.read_with(cx, |panel, _| panel.guide_steps().is_none()));
    assert!(shown("access-guide-show", cx), "the way back is a named action");
    assert!(!shown("access-guide-hide", cx));

    // A refresh of the same state does not bring it back.
    panel.update(cx, |panel, cx| panel.set_state(finished_terminal(), cx));
    assert!(!shown("access-guide", cx));

    // The explicit action returns it, with every step recorded as done.
    click("access-guide-show", cx);
    assert!(shown("access-guide", cx) && shown("guide-complete", cx));
    let (track, steps) = panel.read_with(cx, |panel, _| panel.guide_steps()).expect("guide");
    assert_eq!(track, "terminal");
    assert!(steps.iter().all(|(_, state)| *state == "done"), "{steps:?}");
    assert!(
        !shown("access-guide-show", cx),
        "the action is not offered while the guide is open"
    );
    panel.update(cx, |panel, cx| panel.set_state(finished_terminal(), cx));
    assert!(
        shown("access-guide", cx),
        "a refresh keeps the guide the person asked for"
    );

    // It goes again on request.
    click("access-guide-hide", cx);
    assert!(!shown("access-guide", cx) && shown("access-guide-show", cx));

    // A track the person has not finished keeps the guide without any action. This is a
    // desktop that never completed setup, so it is a new screen: once setup was completed the
    // guide stays closed, whatever the history later holds.
    let mut open_setup = finished_terminal();
    open_setup.history.clear();
    let (panel, cx) = open(open_setup, cx);
    assert!(shown("access-guide", cx) && shown("guide-step-5-now", cx));
    drop(panel);
}

// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]
/// A browser-only setup that is complete hides the guide too, and its guide never lists a
/// project step.
#[gpui::test]
fn a_finished_browser_track_hides_the_guide_and_a_browser_only_guide_has_no_project_step(cx: &mut TestAppContext) {
    let browser_only = |filled: bool| ViewState {
        enabled: true,
        clients: vec![client(Role::Browser, "Synthetic browser")],
        browsers: vec![(Browser::ALL[0], Some(BrowserState::Registered))],
        history: if filled {
            vec![history(HistoryOperation::Fill, "Synthetic browser")]
        } else {
            vec![]
        },
        ..Default::default()
    };
    let (panel, cx) = open(browser_only(false), cx);
    // Registered and paired, not yet tried: the browser track is the one shown.
    let (track, steps) = panel.read_with(cx, |panel, _| panel.guide_steps()).expect("guide");
    assert_eq!(track, "browser");
    assert_eq!(
        steps,
        [
            ("Turn on", "done"),
            ("Register the browser", "done"),
            ("Pair the browser", "done"),
            ("Try it", "now"),
        ]
    );
    assert!(steps.iter().all(|(title, _)| !title.to_lowercase().contains("project")));
    assert!(!shown("guide-step-5-now", cx) && !shown("guide-step-5-todo", cx));
    for number in 1..=4 {
        let title = panel.read_with(cx, |panel, _| panel.text(&format!("guide-step-{number}-title")));
        assert!(title.is_some_and(|title| !title.to_lowercase().contains("project")));
    }
    panel.update(cx, |panel, cx| panel.set_state(browser_only(true), cx));
    assert!(
        !shown("access-guide", cx),
        "the finished browser track hides the stepper"
    );
    let mut revoked = browser_only(true);
    revoked.clients.clear();
    panel.update(cx, |panel, cx| panel.set_state(revoked, cx));
    assert!(!shown("access-guide", cx));
    click("access-guide-show", cx);
    let (_, steps) = panel.read_with(cx, |panel, _| panel.guide_steps()).expect("guide");
    assert_eq!(steps[2..], [("Pair the browser", "now"), ("Try it", "todo")]);
}

// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]
/// Every disabled control states its reason beside it, and an enabled one states none.
#[gpui::test]
fn every_disabled_control_states_its_reason(cx: &mut TestAppContext) {
    let mut state = finished_terminal();
    state.suspended = true;
    state.opened = None;
    let (panel, cx) = open(state, cx);
    let gates = panel.read_with(cx, |panel, _| panel.gates());
    let add = gates
        .iter()
        .find(|gate| gate.name == "access-add-project")
        .expect("add gate");
    assert!(add.disabled && !add.reason.is_empty(), "{add:?}");
    assert!(shown("access-add-project-reason", cx));
    assert_eq!(
        said(&panel, "access-add-project-reason", cx).as_deref(),
        Some("Resume local access to add a project.")
    );
    for gate in &gates {
        assert_eq!(gate.disabled, !gate.reason.is_empty(), "{gate:?}");
    }
    // Back on: the same control states no reason.
    let mut state = finished_terminal();
    state.suspended = false;
    panel.update(cx, |panel, cx| panel.set_state(state, cx));
    draw(cx);
    let gates = panel.read_with(cx, |panel, _| panel.gates());
    let add = gates
        .iter()
        .find(|gate| gate.name == "access-add-project")
        .expect("add gate");
    assert!(!add.disabled && add.reason.is_empty());
    assert!(!shown("access-add-project-reason", cx));
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
/// A project is its folder name with the home-relative path beneath it, and the whole path
/// is the tooltip. Another folder shows its whole path.
#[gpui::test]
fn a_project_shows_its_folder_name_and_home_relative_path_with_the_full_path_as_tooltip(cx: &mut TestAppContext) {
    let mut state = finished_terminal();
    state.projects = vec![
        row("/synthetic/home/work/shop-api", 2, 2),
        row("/synthetic/elsewhere/billing-jobs", 0, 1),
    ];
    let (panel, cx) = open(state, cx);
    assert_eq!(said(&panel, "project-name-0", cx).as_deref(), Some("shop-api"));
    assert_eq!(
        said(&panel, "project-relative-0", cx).as_deref(),
        Some("~/work/shop-api")
    );
    assert_eq!(
        said(&panel, "project-tooltip-0", cx).as_deref(),
        Some("/synthetic/home/work/shop-api")
    );
    assert_eq!(said(&panel, "project-name-1", cx).as_deref(), Some("billing-jobs"));
    assert_eq!(
        said(&panel, "project-relative-1", cx).as_deref(),
        Some("/synthetic/elsewhere/billing-jobs")
    );
    assert_eq!(
        said(&panel, "project-tooltip-1", cx).as_deref(),
        Some("/synthetic/elsewhere/billing-jobs")
    );
    assert!(shown("project-row-0", cx) && shown("project-row-1", cx));
    // The columns of the table, by what each row says.
    assert_eq!(said(&panel, "project-environment-0", cx).as_deref(), Some("default"));
    assert_eq!(said(&panel, "project-summary-0", cx).as_deref(), Some("Ready"));
    assert_eq!(said(&panel, "project-summary-1", cx).as_deref(), Some("1 not bound"));
    assert!(shown("project-ready-0-2-2", cx) && shown("project-ready-1-0-1", cx));
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// The active grants show project, environment, program, end time and use count, never the
/// grant id or a value.
#[gpui::test]
fn each_active_grant_is_a_row_with_project_environment_program_end_time_and_uses(cx: &mut TestAppContext) {
    let mut state = finished_terminal();
    state.grants = vec![GrantRow {
        id: 4242,
        project: key("/synthetic/home/work/shop-api", Some("staging")),
        program: "/usr/bin/cargo".into(),
        arguments: vec!["test".into()],
        client: "Synthetic terminal".into(),
        expires_at: 1_800_000_000,
        remaining: Duration::from_secs(600),
        used: 7,
        use_limit: 100,
        held: true,
        masking: oxidevault_access::protocol::Masking::Captured,
        keys: vec!["DB_PASSWORD".into()],
    }];
    let (panel, cx) = open(state, cx);
    assert_eq!(
        said(&panel, "access-grants-title", cx).as_deref(),
        Some("Active grants (1)")
    );
    assert_eq!(said(&panel, "access-count-grants", cx).as_deref(), Some("1 grant"));
    assert_eq!(said(&panel, "grant-project-0", cx).as_deref(), Some("~/work/shop-api"));
    assert_eq!(said(&panel, "grant-environment-0", cx).as_deref(), Some("staging"));
    assert_eq!(
        said(&panel, "grant-program-0", cx).as_deref(),
        Some("/usr/bin/cargo \"test\"")
    );
    assert_eq!(said(&panel, "grant-uses-0", cx).as_deref(), Some("7 of 100"));
    assert!(said(&panel, "grant-until-0", cx).is_some_and(|until| until.starts_with("until ") && until.len() == 11));
    assert_eq!(
        said(&panel, "grant-held-0", cx).as_deref(),
        Some("Keeps working after lock")
    );
    for part in ["grant-project-0", "grant-actions-0"] {
        assert!(shown(part, cx), "{part}");
    }
    // The area sits above the tabs.
    let grants = cx.debug_bounds("grant-project-0").expect("grant row");
    let tabs = cx.debug_bounds("access-tab-projects").expect("tab");
    assert!(grants.origin.y < tabs.origin.y);
    // Nothing on screen carries the grant id.
    let everything = panel.read_with(cx, |panel, _| format!("{:?}", panel.texts.borrow()));
    assert!(!everything.contains("4242"));
    assert!(!shown("access-grants-empty", cx));
}

// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]
/// Waiting requests and grants are structural areas of the home screen on every tab, with a
/// count in the title and in the header.
#[gpui::test]
fn the_header_counts_and_the_waiting_and_grants_areas_sit_above_the_tabs_on_every_tab(cx: &mut TestAppContext) {
    let mut state = finished_terminal();
    state.projects = vec![
        row("/synthetic/home/work/shop-api", 2, 2),
        row("/synthetic/home/work/other", 0, 1),
    ];
    state.clients = vec![client(Role::Terminal, "One"), client(Role::Browser, "Two")];
    let (panel, cx) = open(state, cx);
    assert_eq!(
        said(&panel, "access-status-enabled", cx).as_deref(),
        Some("Enabled for this vault")
    );
    assert_eq!(said(&panel, "access-count-projects", cx).as_deref(), Some("2 projects"));
    assert_eq!(said(&panel, "access-count-clients", cx).as_deref(), Some("2 clients"));
    assert_eq!(said(&panel, "access-count-waiting", cx).as_deref(), Some("0 requests"));
    assert_eq!(
        said(&panel, "access-waiting-title", cx).as_deref(),
        Some("Waiting for you (0)")
    );
    assert_eq!(
        said(&panel, "access-grants-title", cx).as_deref(),
        Some("Active grants (0)")
    );
    assert_eq!(said(&panel, "access-tab-count-projects", cx).as_deref(), Some("2"));
    assert_eq!(said(&panel, "access-tab-count-clients", cx).as_deref(), Some("2"));
    for tab in ["projects", "clients", "browser", "activity"] {
        let selector: &'static str = Box::leak(format!("access-tab-{tab}").into_boxed_str());
        click(selector, cx);
        assert_eq!(panel.read_with(cx, |panel, _| panel.tab_key()), tab);
        let (waiting, grants, tabs) = (
            cx.debug_bounds("access-waiting-title").expect("waiting area"),
            cx.debug_bounds("access-grants-title").expect("grants area"),
            cx.debug_bounds(selector).expect("tab"),
        );
        assert!(
            waiting.origin.y < grants.origin.y && grants.origin.y < tabs.origin.y,
            "{tab}"
        );
    }
}

#[test]
fn the_screen_is_built_from_the_library_components_of_the_ux_table() {
    // @see docs/specs/300-local-access/spec.md [FR-1]
    // @see docs/specs/300-local-access/design.md [DES-OVR]
    // The screen maps each need to a component. This reads the sources, so a component that is
    // swapped for hand-built rows fails here.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/access");
    let read = |file: &str| std::fs::read_to_string(root.join(file)).expect("source");
    let needs = [
        ("ui/home.rs", "TabBar"),
        ("ui/home.rs", "Tag"),
        ("ui.rs", "GroupBox"),
        ("ui.rs", "Table"),
        ("ui.rs", "Empty"),
        ("ui/guide.rs", "Stepper"),
        ("ui/guide.rs", "Radio"),
        ("ui/projects.rs", "Breadcrumb"),
        ("ui/projects.rs", "DescriptionList"),
        ("ui/projects.rs", "Tooltip"),
        ("ui/browsers.rs", "Collapsible"),
        ("ui/clients.rs", "table("),
        ("ui/activity.rs", "table("),
        ("ui/grants.rs", "table("),
    ];
    for (file, component) in needs {
        assert!(read(file).contains(component), "{file} does not use {component}");
    }
}

// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]
/// Every cell of a table keeps to its column, from a narrow window to a wide one: its content
/// starts at or after the head of its column and ends before the head of the next, and the last
/// ends inside the screen. Nothing is drawn over a neighbour.
#[gpui::test]
fn every_table_cell_keeps_to_its_column_from_620_to_1200_points(cx: &mut TestAppContext) {
    use crate::access::{AliasRow, AliasState, BindingPurpose, BoundField, ProjectAliases};

    let long_path = "/synthetic/home/work/a-rather-long-folder-name/with/several/nested/parts/shop-api";
    let mut state = finished_terminal();
    state.projects = vec![row(long_path, 1, 2), row("/synthetic/home/work/other", 2, 2)];
    state.clients = vec![
        client(Role::Terminal, "A terminal with a rather long label"),
        client(Role::Browser, "Two"),
    ];
    state.history = (0..3)
        .map(|n| HistoryRow {
            time: "2026-12-11T09:30:57Z".into(),
            operation: HistoryOperation::Run,
            caller: format!("Synthetic terminal with a long label {n} (Terminal · 0123abcd)"),
            project: None,
            client: None,
            scope: format!("{long_path} using DATABASE_PASSWORD and API_TOKEN"),
            environment: Some("staging".into()),
            outcome: HistoryOutcome::Delivered,
            receipt: Some("received".into()),
        })
        .collect();
    state.grants = vec![GrantRow {
        id: 1,
        project: key(long_path, Some("staging")),
        program: "/usr/bin/printenv".into(),
        arguments: vec!["APP_MODE".into(), "and a second long argument".into()],
        client: "Synthetic terminal".into(),
        expires_at: 1_800_000_000,
        remaining: Duration::from_secs(600),
        used: 7,
        use_limit: 100,
        held: true,
        masking: oxidevault_access::protocol::Masking::Captured,
        keys: vec!["DB_PASSWORD".into()],
    }];
    state.browsers = vec![
        (
            crate::access::registration::Browser::Chrome,
            Some(BrowserState::OtherInstallation),
        ),
        (
            crate::access::registration::Browser::Firefox,
            Some(BrowserState::Registered),
        ),
    ];
    state.opened = Some(ProjectAliases {
        state: ProjectState::Ready,
        rows: vec![
            AliasRow {
                alias: "login".into(),
                keys: vec!["LOGIN_USER".into(), "LOGIN_PASSWORD".into()],
                state: AliasState::Ready,
                bound: Some(BoundField {
                    binding: "b1".into(),
                    entry: None,
                    field: "UserName".into(),
                    purpose: BindingPurpose::Run,
                }),
            },
            AliasRow {
                alias: "token".into(),
                keys: vec!["TOKEN".into()],
                state: AliasState::Unbound,
                bound: None,
            },
        ],
    });
    let (panel, cx) = open(state, cx);
    let row_ids = |tab: &str, rows: usize| -> Vec<String> {
        if tab == "browser" {
            [
                crate::access::registration::Browser::Chrome,
                crate::access::registration::Browser::Firefox,
            ]
            .iter()
            .map(|browser| slug(browser.label()))
            .collect()
        } else {
            (0..rows).map(|row| row.to_string()).collect()
        }
    };
    let tables: [(&str, &str, usize, usize); 6] = [
        ("projects", "projects", 2, 5),
        ("clients", "paired-clients", 2, 6),
        ("browser", "installed-browsers", 2, 3),
        ("activity", "history", 3, 6),
        ("grants", "active-grants", 1, 6),
        ("aliases", "aliases", 2, 5),
    ];
    for width in [620., 830., 1200.] {
        cx.simulate_resize(gpui::size(gpui::px(width + 32.), gpui::px(2400.)));
        for (tab, head_name, rows, columns) in tables {
            let name = head_name;
            if tab == "aliases" {
                panel.update(cx, |panel, cx| {
                    panel.opened = Some(key("/synthetic/home/work/shop-api", None));
                    cx.notify();
                });
            } else {
                panel.update(cx, |panel, cx| {
                    panel.opened = None;
                    cx.notify();
                });
                let tab = if tab == "grants" { "projects" } else { tab };
                let selector: &'static str = Box::leak(format!("access-tab-{tab}").into_boxed_str());
                click(selector, cx);
            }
            draw(cx);
            let screen = cx.debug_bounds("local-access-panel").expect("screen");
            let heads: Vec<_> = (0..columns)
                .map(|at| cx.debug_bounds(Box::leak(format!("table-head-{name}-{at}").into_boxed_str())))
                .collect();
            assert!(heads[0].is_some(), "{width} {name}: no table drawn");
            for row in row_ids(tab, rows) {
                let table_key = match tab {
                    "projects" => "projects",
                    "clients" => "clients",
                    "activity" => "activity",
                    "grants" => "grants",
                    "browser" => "browsers",
                    _ => "aliases",
                };
                let cells: Vec<_> = (0..columns)
                    .map(|at| cx.debug_bounds(Box::leak(format!("cell-{table_key}-{row}-{at}").into_boxed_str())))
                    .collect();
                for (at, cell) in cells.iter().enumerate() {
                    let cell = cell.unwrap_or_else(|| panic!("{width} {name}: row {row} column {at} missing"));
                    if let Some(head) = heads[at] {
                        assert!(
                            cell.left() + gpui::px(1.) >= head.left(),
                            "{width} {name} r{row} c{at}: starts before its column"
                        );
                    }
                    let limit = heads
                        .get(at + 1)
                        .copied()
                        .flatten()
                        .map_or(screen.right(), |next| next.left());
                    assert!(
                        cell.right() <= limit + gpui::px(1.),
                        "{width} {name} r{row} c{at}: {:?} runs past {:?}",
                        cell.right(),
                        limit
                    );
                }
            }
        }
    }
}

/// The empty grants box shows the command before its Copy button, and a sentence of the
/// status box is not repeated under it.
#[gpui::test]
fn the_empty_grants_box_shows_its_command_and_no_hint_is_said_twice(cx: &mut TestAppContext) {
    let (panel, cx) = open(finished_terminal(), cx);
    assert_eq!(
        said(&panel, "access-grants-command", cx).as_deref(),
        Some("oxidevault-cli run -- /bin/pwd")
    );
    let (command, copy) = (
        cx.debug_bounds("access-grants-command").expect("command"),
        cx.debug_bounds("copy-grants").expect("copy"),
    );
    assert!(command.right() <= copy.left(), "the command comes before Copy");

    let off = "Let paired local clients request credentials or an operation. Each request is reviewed here.";
    let (panel, cx) = open(ViewState::default(), cx);
    let drawn = panel.read_with(cx, |panel, _| {
        panel
            .texts
            .borrow()
            .values()
            .filter(|text| text.as_str() == off)
            .count()
    });
    assert_eq!(drawn, 0, "the status hint is drawn by its own element");
    assert!(shown("access-status-hint", cx));
}

// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]
/// Once setup was completed the guide opens only from **Show setup guide**, also
/// after the last client is revoked, after the history is trimmed, and on a screen opened
/// afresh over a history that shows a delivered run.
#[gpui::test]
fn the_guide_stays_closed_after_the_last_client_is_revoked(cx: &mut TestAppContext) {
    // The same screen, before and after the revoke.
    let (panel, cx) = open(finished_terminal(), cx);
    assert!(!shown("access-guide", cx));
    let mut revoked = finished_terminal();
    revoked.clients.clear();
    panel.update(cx, |panel, cx| panel.set_state(revoked, cx));
    assert!(!shown("access-guide", cx), "no guide by itself after the last revoke");
    assert!(shown("access-guide-show", cx) && shown("access-tab-clients", cx));
    click("access-guide-show", cx);
    assert!(shown("access-guide", cx), "it opens when asked");
    // The history trimmed away as well: the screen remembers that setup was completed.
    click("access-guide-hide", cx);
    let mut trimmed = finished_terminal();
    trimmed.clients.clear();
    trimmed.history.clear();
    panel.update(cx, |panel, cx| panel.set_state(trimmed, cx));
    assert!(!shown("access-guide", cx));
    // A screen opened afresh over the recorded delivered run, with no client left.
    let mut afresh = finished_terminal();
    afresh.clients.clear();
    let (_other, cx) = open(afresh, cx);
    assert!(
        !shown("access-guide", cx),
        "the delivered run shows setup was completed"
    );
}

fn browsers(states: [Option<BrowserState>; 4]) -> ViewState {
    ViewState {
        enabled: true,
        browsers: Browser::ALL.into_iter().zip(states).collect(),
        ..finished_terminal()
    }
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// An installed browser that has never run says so and offers Register, and the
/// empty text names both ways forward.
#[gpui::test]
fn an_installed_browser_that_never_ran_says_so_and_offers_register(cx: &mut TestAppContext) {
    let state = browsers([
        Some(BrowserState::BrowserAbsent),
        Some(BrowserState::BrowserAbsent),
        Some(BrowserState::BrowserAbsent),
        Some(BrowserState::NeverOpened),
    ]);
    let (panel, cx) = open(state, cx);
    click("access-tab-browser", cx);
    assert!(shown("browser-register-firefox", cx), "Register is offered");
    assert!(shown("browser-state-firefox-installed--not-opened-yet", cx));
    assert!(!shown("browsers-empty", cx), "an installed browser is a browser found");
    assert!(
        !shown("browser-register-chrome", cx),
        "a browser not found is in the closed group"
    );
    // Nothing found at all: the empty text names both ways forward.
    let (panel2, cx) = open(
        browsers([
            Some(BrowserState::BrowserAbsent),
            Some(BrowserState::BrowserAbsent),
            Some(BrowserState::BrowserAbsent),
            Some(BrowserState::BrowserAbsent),
        ]),
        cx,
    );
    click("access-tab-browser", cx);
    let next = said(&panel2, "browsers-next", cx).expect("the empty text");
    assert!(next.contains("Install one") && next.contains("open one once"), "{next}");
    assert!(next.contains("Register") && next.contains("Not installed"), "{next}");
    drop(panel);
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// Registering or removing a browser keeps its row, and every other row, where it
/// was, so no other button moves under the pointer.
#[gpui::test]
fn a_browser_row_keeps_its_place_when_it_is_registered_or_removed(cx: &mut TestAppContext) {
    let absent = |states: [Option<BrowserState>; 4]| browsers(states);
    let start = [
        Some(BrowserState::NotRegistered),
        Some(BrowserState::BrowserAbsent),
        Some(BrowserState::BrowserAbsent),
        Some(BrowserState::NeverOpened),
    ];
    let (panel, cx) = open(absent(start), cx);
    click("access-tab-browser", cx);
    click("browser-absent-toggle", cx);
    let places = |cx: &mut VisualTestContext| {
        draw(cx);
        ["chrome", "chromium", "edge", "firefox"]
            .map(|name| {
                let row: &'static str = Box::leak(format!("browser-row-{name}").into_boxed_str());
                let register: &'static str = Box::leak(format!("browser-register-{name}").into_boxed_str());
                (cx.debug_bounds(row), cx.debug_bounds(register))
            })
            .to_vec()
    };
    let before = places(cx);
    assert!(
        before.iter().all(|(row, register)| row.is_some() && register.is_some()),
        "{before:?}"
    );
    // Register Chromium, which was listed as not installed: its row goes on being there.
    click("browser-register-chromium", cx);
    let mut registered = start;
    registered[1] = Some(BrowserState::Registered);
    panel.update(cx, |panel, cx| panel.set_state(absent(registered), cx));
    let after = places(cx);
    for (index, name) in ["chrome", "chromium", "edge", "firefox"].iter().enumerate() {
        assert_eq!(before[index].0, after[index].0, "the {name} row has not moved");
        // The label may change from Register to Repair, so the place is its top left corner.
        assert_eq!(
            before[index].1.map(|bounds| bounds.origin),
            after[index].1.map(|bounds| bounds.origin),
            "the {name} button has not moved"
        );
    }
    assert!(shown("browser-remove-chromium", cx), "and it can now be removed");
    // And removing it leaves it in place again.
    click("browser-remove-chromium", cx);
    panel.update(cx, |panel, cx| panel.set_state(absent(start), cx));
    let removed = places(cx);
    for index in 0..4 {
        assert_eq!(before[index].0, removed[index].0);
        assert_eq!(before[index].1.map(|b| b.origin), removed[index].1.map(|b| b.origin));
    }
}

fn upkeep_client(
    id: &str,
    label: &str,
    created_days: Option<i64>,
    last_days: Option<i64>,
    from_days: Option<i64>,
) -> ClientRow {
    let ago = |days: i64| {
        jiff::Timestamp::from_second(jiff::Timestamp::now().as_second() - days * 86_400 - 60)
            .expect("time")
            .to_string()
    };
    ClientRow {
        id: id.into(),
        role: Role::Terminal,
        label: label.into(),
        created: created_days.map(ago),
        client_label: None,
        pause: None,
        pairing_use: None,
        last_request: last_days.map(ago),
        record_from: from_days.map(ago),
    }
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// The Clients tab marks a client with no request in seven days and removes the
/// unused ones together after one confirmation that names them. A client used within seven
/// days stays, and so does one whose record may have been trimmed.
#[gpui::test]
fn remove_unused_names_the_unused_clients_and_never_removes_a_used_one(cx: &mut TestAppContext) {
    use super::clients::{Upkeep, upkeep};
    let clients = vec![
        upkeep_client("aaaaaaaa11111111", "Used terminal", Some(40), Some(2), None),
        upkeep_client("bbbbbbbb22222222", "Idle terminal", Some(40), Some(20), None),
        upkeep_client("cccccccc33333333", "Never used terminal", Some(30), None, None),
        upkeep_client("dddddddd44444444", "New terminal", Some(2), None, None),
        upkeep_client("eeeeeeee55555555", "Trimmed terminal", Some(40), None, Some(3)),
    ];
    let now = jiff::Timestamp::now();
    let kinds: Vec<_> = clients.iter().map(|client| upkeep(client, None, now)).collect();
    assert_eq!(
        kinds,
        [
            Upkeep::Active,
            Upkeep::Unused,
            Upkeep::Unused,
            Upkeep::Recent,
            Upkeep::Unknown
        ]
    );
    let mut state = finished_terminal();
    state.clients = clients;
    let (panel, cx) = open(state, cx);
    let revoked = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink = revoked.clone();
    cx.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &Action, _| {
            if let Action::Revoke { id, .. } = event {
                sink.borrow_mut().push(id.clone());
            }
        })
        .detach();
    });
    click("access-tab-clients", cx);
    assert_eq!(
        said(&panel, "clients-unused", cx).as_deref(),
        Some("2 clients made no request in 7 days.")
    );
    assert_eq!(
        said(&panel, "client-upkeep-1", cx).as_deref(),
        Some("No request in 7 days")
    );
    assert!(said(&panel, "client-upkeep-2", cx).is_some());
    assert!(said(&panel, "client-upkeep-0", cx).is_none() && said(&panel, "client-upkeep-3", cx).is_none());
    let trimmed = said(&panel, "client-upkeep-4", cx).expect("the trimmed client says why");
    assert!(
        trimmed.contains("trimmed") && !trimmed.contains("No request in 7 days"),
        "{trimmed}"
    );
    click("access-remove-unused", cx);
    let (title, body, confirm) = panel.read_with(cx, |panel, _| {
        let (title, body, confirm) = panel.confirmation().expect("a confirmation");
        (title.to_owned(), body.to_owned(), confirm.to_owned())
    });
    assert_eq!(
        (title.as_str(), confirm.as_str()),
        ("Remove these unused clients?", "Remove unused")
    );
    assert!(
        body.contains("Idle terminal") && body.contains("Never used terminal"),
        "{body}"
    );
    for kept in ["Used terminal", "New terminal", "Trimmed terminal"] {
        assert!(!body.contains(kept), "{kept} is not named: {body}");
    }
    assert!(revoked.borrow().is_empty(), "nothing before the confirmation");
    // The idle client makes a request while the confirmation is open: it stays.
    let mut busy = finished_terminal();
    busy.clients = vec![
        upkeep_client("aaaaaaaa11111111", "Used terminal", Some(40), Some(2), None),
        upkeep_client("bbbbbbbb22222222", "Idle terminal", Some(40), Some(0), None),
        upkeep_client("cccccccc33333333", "Never used terminal", Some(30), None, None),
        upkeep_client("dddddddd44444444", "New terminal", Some(2), None, None),
        upkeep_client("eeeeeeee55555555", "Trimmed terminal", Some(40), None, Some(3)),
    ];
    panel.update(cx, |panel, cx| panel.set_state(busy, cx));
    click("access-confirm-ok", cx);
    assert_eq!(
        *revoked.borrow(),
        ["cccccccc33333333"],
        "only a client still unused goes"
    );
}

/// A client with the record unreadable, or no time to go by, is never called unused.
#[test]
fn a_client_is_unused_only_when_the_record_can_show_it() {
    use super::clients::{Upkeep, upkeep};
    let now = jiff::Timestamp::now();
    let case = |created, last, from| upkeep(&upkeep_client("x", "x", created, last, from), None, now);
    assert_eq!(case(Some(40), Some(8), None), Upkeep::Unused);
    assert_eq!(case(Some(40), Some(6), None), Upkeep::Active);
    assert_eq!(case(Some(8), None, None), Upkeep::Unused);
    assert_eq!(case(Some(6), None, None), Upkeep::Recent);
    assert_eq!(
        case(None, None, None),
        Upkeep::Recent,
        "paired before times were recorded"
    );
    // The record starts after the window began: a request may have been trimmed away.
    assert_eq!(case(Some(40), None, Some(5)), Upkeep::Unknown);
    assert_eq!(
        case(Some(40), None, Some(9)),
        Upkeep::Unused,
        "the record covers the window"
    );
    // The newest request survives trimming, so an old newest request proves it.
    assert_eq!(case(Some(40), Some(20), Some(5)), Upkeep::Unused);
    // A time that cannot be read is no proof.
    let mut broken = upkeep_client("x", "x", Some(40), None, None);
    broken.last_request = Some("not a time".into());
    assert_eq!(upkeep(&broken, None, now), Upkeep::Unknown);
    broken.last_request = None;
    broken.created = Some("garbage".into());
    assert_eq!(upkeep(&broken, None, now), Upkeep::Unknown);
    // A request the history on screen shows counts too.
    let recent = upkeep_client("x", "x", Some(40), Some(20), None);
    let shown = jiff::Timestamp::from_second(now.as_second() - 3_600)
        .unwrap()
        .to_string();
    assert_eq!(upkeep(&recent, Some(&shown), now), Upkeep::Active);
}

#[gpui::test]
fn removal_keeps_tab_inside_and_escape_cancels(cx: &mut TestAppContext) {
    let (panel, cx) = open(finished_terminal(), cx);
    click("access-tab-clients", cx);
    click("access-revoke-0", cx);
    assert!(shown("access-confirm", cx));
    let cancel = cx.update(|window, cx| window.focused(cx).expect("initial focus"));
    assert!(cx.update(|window, cx| panel.read(cx).cancel_focus.is_focused(window)));
    for key in ["tab", "shift-tab"] {
        cx.simulate_keystrokes(key);
        draw(cx);
        assert!(!cx.update(|window, _| cancel.is_focused(window)));
        cx.simulate_keystrokes(key);
        draw(cx);
        assert!(
            cx.update(|window, _| cancel.is_focused(window)),
            "{key} left the confirmation"
        );
    }
    cx.simulate_keystrokes("escape");
    assert!(!shown("access-confirm", cx));
    assert!(cx.update(|window, cx| panel.read(cx).focus.contains_focused(window, cx)));
}

#[gpui::test]
fn onboarding_another_terminal_opens_the_existing_pair_flow(cx: &mut TestAppContext) {
    let mut initial = finished_terminal();
    initial.clients[0].client_label = Some("terminal2".into());
    let (panel, cx) = open(initial, cx);
    let pairs = Rc::new(RefCell::new(0));
    let sink = pairs.clone();
    cx.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &Action, _| {
            if matches!(event, Action::Pair(Role::Terminal, _)) {
                *sink.borrow_mut() += 1;
            }
        })
        .detach();
    });
    click("access-pair-another", cx);
    assert_eq!(*pairs.borrow(), 1);
    assert!(shown("access-tab-selected-clients", cx));
    assert!(!shown("access-pair-another", cx));
    assert!(
        said(&panel, "pair-command-line", cx)
            .unwrap()
            .contains("OXIDEVAULT_CLIENT=terminal3 oxidevault-cli pair")
    );
    let mut state = finished_terminal();
    state.history.clear();
    let (_panel, cx) = open(state, cx);
    assert!(shown("access-pair-another", cx));
    let mut state = finished_terminal();
    state.suspended = true;
    let (_panel, cx) = open(state, cx);
    assert!(!shown("access-pair-another", cx));
}

#[gpui::test]
fn onboarding_first_terminal_explains_command_discovery(cx: &mut TestAppContext) {
    let (panel, cx) = open(
        ViewState {
            enabled: true,
            ..Default::default()
        },
        cx,
    );
    assert!(!shown("access-pair-another", cx));
    assert!(
        said(&panel, "cli-discovery", cx)
            .unwrap()
            .contains("command -v oxidevault-cli")
    );
    assert_eq!(
        said(&panel, "pair-command-line", cx).as_deref(),
        Some("oxidevault-cli pair")
    );
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// Each terminal row says who works through the pairing and offers each other use.
/// A browser has none.
#[gpui::test]
fn the_clients_tab_shows_and_changes_the_use_of_a_terminal(cx: &mut TestAppContext) {
    use oxidevault_access::protocol::PairingUse;
    let row = |role, id: &str, pairing_use| ClientRow {
        id: id.into(),
        pairing_use,
        ..client(role, id)
    };
    let mut state = finished_terminal();
    state.clients = vec![
        row(Role::Terminal, "unset", None),
        row(Role::Terminal, "agents", Some(PairingUse::Agent)),
        row(Role::Terminal, "persons", Some(PairingUse::Person)),
        row(Role::Browser, "browser", None),
    ];
    let (panel, cx) = open(state, cx);
    let changes = Rc::new(RefCell::new(Vec::<(String, PairingUse)>::new()));
    let sink = changes.clone();
    cx.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &Action, _| {
            if let Action::SetClientUse { id, pairing_use, .. } = event {
                sink.borrow_mut().push((id.clone(), *pairing_use));
            }
        })
        .detach();
    });
    click("access-tab-clients", cx);
    let uses: Vec<_> = (0..4)
        .map(|index| said(&panel, &format!("client-use-{index}"), cx))
        .collect();
    let text = |value: &str| Some(value.to_owned());
    assert_eq!(uses, [text("use not set"), text("agent"), text("person"), None]);
    for (name, present) in [
        ("client-set-agent-0", true),
        ("client-set-person-0", true),
        ("client-set-agent-1", false),
        ("client-set-person-1", true),
        ("client-set-agent-2", true),
        ("client-set-person-2", false),
        ("client-set-agent-3", false),
        ("client-set-person-3", false),
    ] {
        assert_eq!(cx.debug_bounds(name).is_some(), present, "{name}");
    }
    click("client-set-agent-0", cx);
    click("client-set-person-1", cx);
    assert_eq!(
        *changes.borrow(),
        [
            ("unset".to_owned(), PairingUse::Agent),
            ("agents".to_owned(), PairingUse::Person)
        ]
    );
}

// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]
/// A paused client says why and for how long, and **Resume** is on its row only.
#[gpui::test]
fn a_paused_client_says_why_and_has_resume(cx: &mut TestAppContext) {
    use crate::access::PauseReason;
    let until = cx.background_executor.now() + std::time::Duration::from_secs(241);
    let mut state = finished_terminal();
    state.clients = [
        Some(PauseReason::Denied),
        Some(PauseReason::DeniedTogether),
        Some(PauseReason::Unanswered),
        None,
    ]
    .into_iter()
    .enumerate()
    .map(|(index, reason)| ClientRow {
        id: format!("client-{index}"),
        pause: reason.map(|reason| (reason, until)),
        ..client(Role::Terminal, "Synthetic terminal")
    })
    .collect();
    let (panel, cx) = open(state, cx);
    let resumed = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink = resumed.clone();
    cx.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &Action, _| {
            if let Action::ResumeClient { id, .. } = event {
                sink.borrow_mut().push(id.clone());
            }
        })
        .detach();
    });
    click("access-tab-clients", cx);
    for (index, text) in [
        "Paused: 3 requests denied in a row. 5 min left.",
        "Paused: 6 requests denied in 10 minutes, all clients together. 5 min left.",
        "Paused: 3 requests in a row not answered. 5 min left.",
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            said(&panel, &format!("client-paused-{index}"), cx).as_deref(),
            Some(text)
        );
    }
    assert!(said(&panel, "client-paused-3", cx).is_none());
    assert!(cx.debug_bounds("client-resume-3").is_none());
    click("client-resume-1", cx);
    assert_eq!(*resumed.borrow(), ["client-1"]);
}
