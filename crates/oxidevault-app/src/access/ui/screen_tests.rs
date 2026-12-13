//! GPUI tests of the local access screen that need a state the real desktop cannot reach
//! cheaply: a finished setup, a suspended desktop, grants and paths outside the test home.
//! Each drives the real [`Panel`] with a synthetic [`ViewState`] and asserts structure and
//! labels. None compares a screenshot. The tests of the real desktop are in
//! `tests/local_access_screen.rs`.

use std::path::PathBuf;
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

/// The stepper is not shown once a track is complete, and returns only from the explicit
/// **Show setup guide** action. [FR-13] [DES-SCREENS]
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

    // A track the person has not finished keeps the guide without any action.
    let mut open_setup = finished_terminal();
    open_setup.history.clear();
    panel.update(cx, |panel, cx| panel.set_state(open_setup, cx));
    assert!(shown("access-guide", cx) && shown("guide-step-5-now", cx));
}

/// A browser-only setup that is complete hides the guide too, and its guide never lists a
/// project step. [FR-13]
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
    assert!(shown("access-guide-show", cx));
}

/// Every disabled control states its reason beside it, and an enabled one states none.
/// [FR-13] [NFR-6]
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

/// A project is its folder name with the home-relative path beneath it, and the whole path
/// is the tooltip. Another folder shows its whole path. [FR-14]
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

/// The active grants show project, environment, program, end time and use count, never the
/// grant id or a value. [FR-14] [DES-SCREENS]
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

/// Waiting requests and grants are structural areas of the home screen on every tab, with a
/// count in the title and in the header. [FR-14] [DES-SCREENS]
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
    // [DES-UX] maps each need to a component. This reads the sources, so a component that is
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

/// Every cell of a table keeps to its column, from a narrow window to a wide one: its content
/// starts at or after the head of its column and ends before the head of the next, and the last
/// ends inside the screen. Nothing is drawn over a neighbour. [DES-SCREENS]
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
