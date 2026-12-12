//! GPUI tests of the request cards, the grant controls, the bind panel and the pause controls
//! (task 7.4). Each drives the real [`Panel`] with a synthetic [`ViewState`] and asserts
//! structure, labels and the actions it emits. None compares a screenshot. The same controls
//! are driven against the real desktop in `tests/local_access_screen.rs`.
//!
//! Every name, path and entry here is synthetic, and no field value exists in this file.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-13] [FR-14] [FR-17] [FR-18] [DES-SCREENS] [DES-GRANT] [DES-MULTI]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use gpui_component::Root;

use super::timed::{Lifetime, Timed};
use super::*;
use crate::access::{AliasRow, LiteralKey, Login, ReleasedValue, RunSummary};

type Log = Rc<RefCell<Vec<String>>>;

fn open(state: ViewState, cx: &mut TestAppContext) -> (Entity<Panel>, Log, &mut VisualTestContext) {
    cx.update(gpui_component::init);
    let mut panel = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| Panel::new(state, window, cx));
        panel = Some(view.clone());
        Root::new(view, window, cx)
    });
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(2600.)));
    let panel = panel.expect("panel");
    let log = Log::default();
    let sink = log.clone();
    cx.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &Action, _| {
            let line = match event {
                Action::AllowFor {
                    lifetime_secs, keep, ..
                } => format!("allow-for {lifetime_secs} {keep}"),
                Action::Decide { allow, .. } => format!("decide {allow}"),
                Action::StopGrant(_) => "stop-grant".to_owned(),
                Action::Pause => "pause".to_owned(),
                Action::PauseProject(_) => "pause-project".to_owned(),
                Action::ResumeProject(_) => "resume-project".to_owned(),
                Action::Bind { alias, field, .. } => format!("bind {alias} {field}"),
                Action::Resume => "resume".to_owned(),
                _ => return,
            };
            sink.borrow_mut().push(line);
        })
        .detach();
    });
    draw(cx);
    (panel, log, cx)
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

fn gate(panel: &Entity<Panel>, name: &str, cx: &VisualTestContext) -> Option<Gate> {
    panel.read_with(cx, |panel, _| panel.gates().into_iter().find(|gate| gate.name == name))
}

fn key(path: &str) -> ProjectKey {
    ProjectKey {
        path: PathBuf::from(path),
        environment: None,
    }
}

fn value(key: &str, alias: &str, entry: &str, field: &str) -> ReleasedValue {
    ReleasedValue {
        key: key.into(),
        alias: alias.into(),
        entry: entry.into(),
        field: field.into(),
    }
}

fn run_card(program: &str, arguments: &[&str], project: &str) -> PromptSummary {
    PromptSummary {
        id: ApprovalId(7),
        heading: "Run a command".into(),
        details: vec![],
        choices: vec![],
        project: Some(PathBuf::from(project)),
        environment: None,
        run: Some(RunSummary {
            program: program.into(),
            arguments: arguments.iter().map(|argument| (*argument).to_owned()).collect(),
            recipient: "Synthetic terminal (terminal, 0123)".into(),
            values: vec![
                value("DB_USER", "db_user", "Shop database", "UserName"),
                value("DB_PASSWORD", "db_password", "Shop database", "Password"),
            ],
            literals: vec![LiteralKey {
                key: "PLAIN".into(),
                value: "synthetic-literal".into(),
            }],
        }),
    }
}

fn waiting(card: PromptSummary) -> ViewState {
    ViewState {
        enabled: true,
        pending: Some(card),
        remaining: Some(Duration::from_secs(51)),
        idle_minutes: 5,
        home: Some(PathBuf::from("/synthetic/home")),
        ..Default::default()
    }
}

fn plain_run() -> ViewState {
    waiting(run_card(
        "/usr/bin/npm",
        &["test", "--watch"],
        "/synthetic/home/work/shop-api",
    ))
}

/// A card that is not a run: a pairing, a fill and a workflow-status card.
fn other_cards() -> [PromptSummary; 3] {
    let card = |heading: &str, details: &[&str], choices: Vec<Login>| PromptSummary {
        id: ApprovalId(8),
        heading: heading.into(),
        details: details.iter().map(|text| (*text).to_owned()).collect(),
        choices,
        project: None,
        environment: None,
        run: None,
    };
    let entry = entry_id;
    [
        card("Pair this terminal?", &["Synthetic terminal", "Code 123456"], vec![]),
        card(
            "Choose a login to fill",
            &["https://synthetic.invalid"],
            vec![
                login(entry(1), "Shop account", "alice@synthetic.invalid"),
                login(entry(2), "Shop account (staging)", ""),
            ],
        ),
        card("Read workflow status?", &["synthetic-org/synthetic-repo"], vec![]),
    ]
}

fn login(id: EntryId, title: &str, user: &str) -> Login {
    Login {
        id,
        title: title.into(),
        user: user.into(),
    }
}

fn entry_id(n: u128) -> EntryId {
    format!("00000000-0000-0000-0000-{n:012}")
        .parse()
        .map(EntryId::from_uuid)
        .expect("synthetic id")
}

/// [FR-14] criterion 1: a description list, then a table of key and source. Program,
/// arguments and project are whole, wrap instead of being cut off, and stay escaped.
#[gpui::test]
fn the_run_card_is_a_description_list_then_a_key_table_with_whole_wrapping_escaped_values(cx: &mut TestAppContext) {
    let long = format!("/synthetic/home/{}", "deeply-nested-folder/".repeat(14));
    let state = waiting(run_card("/usr/bin/npm", &["test", "a\nb\u{202e}c"], &long));
    let (panel, _, cx) = open(state, cx);
    // The description list reads top to bottom, then the table, then the notes below it.
    let order = [
        "approval-program",
        "approval-arguments",
        "approval-project",
        "approval-environment",
        "approval-recipient",
        "approval-value-0",
        "approval-value-1",
        "approval-literals",
        "approval-remaining",
        "access-allow",
    ];
    let tops: Vec<_> = order
        .iter()
        .map(|selector| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector}"))
                .top()
        })
        .collect();
    assert!(tops.is_sorted(), "card order {tops:?}");
    // The table has its column heads and one row per key with its source.
    assert_eq!(
        said(&panel, "approval-source-0", cx).as_deref(),
        Some("UserName of \u{201c}Shop database\u{201d}")
    );
    assert_eq!(
        said(&panel, "approval-alias-1", cx).as_deref(),
        Some("alias db_password")
    );
    assert_eq!(
        said(&panel, "approval-literals", cx).as_deref(),
        Some("1 literal key: PLAIN")
    );
    // Whole, not truncated: the project path is the entire path, and it takes several lines.
    assert_eq!(said(&panel, "approval-project", cx), Some(display_text(&long)));
    let (short, tall) = (
        cx.debug_bounds("approval-program").expect("program").size.height,
        cx.debug_bounds("approval-project").expect("project").size.height,
    );
    assert!(tall > short * 2., "a long path wraps: {short:?} against {tall:?}");
    // Control and bidirectional characters stay escaped.
    let arguments = said(&panel, "approval-arguments", cx).expect("arguments");
    assert!(oxidevault_access::protocol::displayable(&arguments), "{arguments}");
    assert!(
        arguments.contains("\\n") && arguments.contains("\\u{202e}"),
        "{arguments}"
    );
    assert!(
        arguments.starts_with("\"test\" \""),
        "each argument is quoted: {arguments}"
    );
}

/// [FR-18] criterion 2: Deny, Allow for… and Allow once, with Allow once the only filled
/// button. Allow for… lists the four times and Custom…, and nothing is chosen in advance.
#[gpui::test]
fn the_run_card_offers_deny_allow_for_and_allow_once_and_preselects_no_time(cx: &mut TestAppContext) {
    let (panel, log, cx) = open(plain_run(), cx);
    for selector in ["access-deny", "access-allow-for", "access-allow"] {
        assert!(shown(selector, cx), "{selector}");
    }
    let (deny, allow_for, allow) = (
        cx.debug_bounds("access-deny").expect("deny").left(),
        cx.debug_bounds("access-allow-for").expect("allow for").left(),
        cx.debug_bounds("access-allow").expect("allow once").left(),
    );
    assert!(deny < allow_for && allow_for < allow, "Deny, Allow for…, Allow once");
    assert!(
        !shown("access-allow-for-panel", cx),
        "the times stay closed until asked for"
    );
    click("access-allow-for", cx);
    assert!(shown("access-allow-for-panel", cx));
    for time in ["15m", "30m", "1h", "4h", "custom"] {
        let selector: &'static str = Box::leak(format!("access-lifetime-{time}").into_boxed_str());
        let mark: &'static str = Box::leak(format!("access-lifetime-selected-{time}").into_boxed_str());
        assert!(shown(selector, cx), "{selector}");
        assert!(!shown(mark, cx), "no time is preselected: {mark}");
    }
    // The confirming action waits for a choice and says why.
    let confirm = gate(&panel, "access-allow-for-confirm", cx).expect("confirm gate");
    assert!(
        confirm.disabled && confirm.reason == "Choose how long first.",
        "{confirm:?}"
    );
    click("access-allow-for-confirm", cx);
    assert!(log.borrow().is_empty(), "nothing was sent without a choice");
    // Choosing marks the choice, names it on the confirming action and still sends nothing.
    click("access-lifetime-1h", cx);
    assert!(shown("access-lifetime-selected-1h", cx) && !shown("access-lifetime-selected-15m", cx));
    assert!(log.borrow().is_empty());
    click("access-allow-for-confirm", cx);
    assert_eq!(*log.borrow(), ["allow-for 3600 false"]);

    // Another card, or none, starts clean: the last choice is not remembered.
    let mut next = plain_run();
    next.pending.as_mut().expect("card").id = ApprovalId(9);
    panel.update(cx, |panel, cx| panel.set_state(next, cx));
    draw(cx);
    assert!(!shown("access-allow-for-panel", cx));
    click("access-allow-for", cx);
    assert!(!shown("access-lifetime-selected-1h", cx));
}

/// Criterion 2: Custom takes a number and a unit and rejects a time outside 5 minutes to
/// 12 hours, each with its reason.
#[gpui::test]
fn custom_takes_a_number_and_a_unit_and_refuses_a_time_outside_five_minutes_to_twelve_hours(cx: &mut TestAppContext) {
    let (panel, log, cx) = open(plain_run(), cx);
    click("access-allow-for", cx);
    click("access-lifetime-custom", cx);
    assert!(shown("access-lifetime-selected-custom", cx));
    assert!(shown("access-custom-amount", cx) && shown("access-custom-unit-minutes", cx));
    assert!(!shown("access-custom-unit-selected-minutes", cx) && !shown("access-custom-unit-selected-hours", cx));
    let set = |text: &str, cx: &mut VisualTestContext| {
        let text = text.to_owned();
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel
                    .custom_amount
                    .update(cx, |input, cx| input.set_value(text, window, cx));
            });
        });
        draw(cx);
    };
    let reason = |cx: &mut VisualTestContext| said(&panel, "access-custom-reason", cx);
    assert!(reason(cx).is_some_and(|reason| reason.contains("Enter a whole number")));
    click("access-custom-unit-minutes", cx);
    assert!(shown("access-custom-unit-selected-minutes", cx));
    for (amount, word) in [("4", "shorter"), ("721", "longer")] {
        set(amount, cx);
        let text = reason(cx).expect("a reason is stated");
        assert!(
            text.contains(word) && text.contains("5 minutes to 12 hours"),
            "{amount}: {text}"
        );
        let confirm = gate(&panel, "access-allow-for-confirm", cx).expect("confirm gate");
        assert!(confirm.disabled && confirm.reason == text, "{confirm:?}");
        click("access-allow-for-confirm", cx);
        assert!(log.borrow().is_empty(), "{amount} minutes was not sent");
    }
    click("access-custom-unit-hours", cx);
    set("13", cx);
    assert!(reason(cx).is_some_and(|text| text.contains("longer")));
    set("90", cx);
    click("access-custom-unit-minutes", cx);
    assert!(reason(cx).is_none(), "a time in range states no reason");
    assert!(shown("access-allow-for-confirm", cx));
    click("access-allow-for-confirm", cx);
    assert_eq!(*log.borrow(), ["allow-for 5400 false"]);
}

/// Criterion 2: neither allow action accepts input for 500 ms, in the view; the desktop holds
/// the same guard where the action is handled.
#[gpui::test]
fn neither_allow_action_accepts_input_while_the_card_is_guarded(cx: &mut TestAppContext) {
    let mut guarded = plain_run();
    guarded.allow_guarded = true;
    let (panel, log, cx) = open(guarded, cx);
    let allow_for = gate(&panel, "access-allow-for", cx).expect("gate");
    let allow = gate(&panel, "access-allow", cx).expect("gate");
    assert!(allow_for.disabled && allow.disabled && !allow_for.reason.is_empty());
    click("access-allow-for", cx);
    click("access-allow", cx);
    assert!(!shown("access-allow-for-panel", cx) && log.borrow().is_empty());
    // A choice made earlier still cannot be confirmed while the card is guarded.
    panel.update(cx, |panel, cx| {
        panel.timed = Some(Timed {
            id: ApprovalId(7),
            lifetime: Some(Lifetime::Preset(2)),
            unit: None,
            keep: false,
        });
        cx.notify();
    });
    draw(cx);
    assert!(shown("access-allow-for-guarded", cx));
    click("access-allow-for-confirm", cx);
    assert!(log.borrow().is_empty(), "guarded: nothing is approved");
    let mut open_again = plain_run();
    open_again.allow_guarded = false;
    panel.update(cx, |panel, cx| panel.set_state(open_again, cx));
    draw(cx);
    click("access-allow-for-confirm", cx);
    assert_eq!(*log.borrow(), ["allow-for 3600 false"]);
}

/// Criterion 2: the timed action is absent, with its reason, when eight grants are active.
#[gpui::test]
fn the_timed_action_is_absent_with_its_reason_when_the_grant_cap_is_reached(cx: &mut TestAppContext) {
    let mut state = plain_run();
    state.grant_cap = true;
    let (panel, _, cx) = open(state, cx);
    assert!(!shown("access-allow-for", cx) && !shown("access-allow-for-panel", cx));
    assert!(shown("access-allow", cx) && shown("access-deny", cx));
    let reason = said(&panel, "access-allow-for-absent", cx).expect("the reason is shown");
    assert!(
        reason.contains("8 timed approvals") && reason.contains("Allow once"),
        "{reason}"
    );
    assert!(shown("access-allow-for-absent", cx));
}

/// [FR-18] criterion 3: the box is unticked, names the keys that stay available, and the card
/// says when the grant would end at the lock, with the idle lock time.
#[gpui::test]
fn the_keep_box_is_unticked_names_the_keys_and_the_card_says_when_a_grant_ends_at_lock(cx: &mut TestAppContext) {
    let (panel, log, cx) = open(plain_run(), cx);
    click("access-allow-for", cx);
    assert!(shown("access-keep", cx), "the box is on the run card");
    assert!(!shown("access-keep-selected", cx), "unticked by default");
    assert_eq!(
        said(&panel, "access-keep-keys", cx).as_deref(),
        Some("These keys stay available: DB_USER, DB_PASSWORD.")
    );
    // No time chosen: no warning yet. A time that is not longer than the idle lock: none either.
    assert!(!shown("approval-ends-at-lock", cx));
    click("access-lifetime-15m", cx);
    // The idle lock is 5 minutes, and 15 minutes is longer.
    let warning = said(&panel, "approval-ends-at-lock", cx).expect("the card says the grant ends at lock");
    assert!(
        warning.contains("ends when the vault locks") && warning.contains("5 minutes"),
        "{warning}"
    );
    assert_eq!(said(&panel, "approval-idle-lock", cx).as_deref(), Some("5 minutes"));
    assert!(shown("approval-ends-at-lock", cx) && shown("approval-idle-lock", cx));
    // Ticking the box removes the warning and states the exposure instead.
    click("access-keep", cx);
    assert!(shown("access-keep-selected", cx) && !shown("approval-ends-at-lock", cx));
    assert!(said(&panel, "approval-keep-disclosure", cx).is_some_and(|text| text.contains("memory")));
    click("access-allow-for-confirm", cx);
    assert_eq!(*log.borrow(), ["allow-for 900 true"]);

    // With a longer idle lock, a time inside it carries no warning.
    let mut long_idle = plain_run();
    long_idle.idle_minutes = 30;
    let (panel, _, cx) = open(long_idle, cx);
    click("access-allow-for", cx);
    click("access-lifetime-15m", cx);
    assert!(!shown("approval-ends-at-lock", cx) && said(&panel, "approval-ends-at-lock", cx).is_none());
    click("access-lifetime-1h", cx);
    let warning = said(&panel, "approval-ends-at-lock", cx).expect("1 hour outlasts a 30 minute idle lock");
    assert!(warning.contains("30 minutes"), "{warning}");
}

/// [FR-18] criterion 6: a fill card, a pairing card and a workflow-status card never offer a
/// time. The fill card lists its entries as a single-choice list with a mark, and Allow once
/// says why it waits.
#[gpui::test]
fn no_card_but_a_run_offers_a_timed_action_and_the_fill_card_is_a_single_choice_list(cx: &mut TestAppContext) {
    for card in other_cards() {
        let heading = card.heading.clone();
        let fill = !card.choices.is_empty();
        let (panel, _, cx) = open(waiting(card), cx);
        for absent in [
            "access-allow-for",
            "access-allow-for-panel",
            "access-allow-for-absent",
            "access-keep",
            "access-lifetime-1h",
        ] {
            assert!(!shown(absent, cx), "{heading}: {absent}");
        }
        assert!(shown("access-deny", cx) && shown("access-allow", cx), "{heading}");
        if !fill {
            continue;
        }
        // Single choice with a mark. Nothing is chosen in advance.
        assert!(shown("access-login-0", cx) && shown("access-login-1", cx));
        assert!(!shown("access-login-selected-0", cx) && !shown("access-login-selected-1", cx));
        let waits = gate(&panel, "access-allow", cx).expect("gate");
        assert!(
            waits.disabled && waits.reason == "Choose the login to fill first.",
            "{waits:?}"
        );
        assert!(shown("access-allow-reason", cx));
        click("access-login-1", cx);
        assert!(shown("access-login-selected-1", cx) && !shown("access-login-selected-0", cx));
        click("access-login-0", cx);
        assert!(shown("access-login-selected-0", cx) && !shown("access-login-selected-1", cx));
        let ready = gate(&panel, "access-allow", cx).expect("gate");
        assert!(!ready.disabled && ready.reason.is_empty(), "{ready:?}");
    }
}

/// [FR-18] criterion 7: every string on a grant row, none a value, and **Stop** on each row.
#[gpui::test]
fn each_grant_row_has_stop_and_every_string_on_it_is_a_name_a_time_or_a_count(cx: &mut TestAppContext) {
    const MARKER: &str = "synthetic-marker-value";
    let grant = |program: &str| crate::access::GrantRow {
        id: 4242,
        project: key("/synthetic/home/work/shop-api"),
        program: program.into(),
        arguments: vec!["test".into()],
        client: "Synthetic terminal".into(),
        expires_at: 1_800_000_000,
        remaining: Duration::from_secs(600),
        used: 7,
        use_limit: 100,
        held: true,
        keys: vec!["DB_PASSWORD".into()],
    };
    let mut state = ViewState {
        enabled: true,
        home: Some(PathBuf::from("/synthetic/home")),
        ..Default::default()
    };
    state.grants = vec![grant("/usr/bin/cargo"), grant("/usr/bin/npm")];
    let (panel, log, cx) = open(state, cx);
    let strings = panel.read_with(cx, |panel, _| panel.texts_prefixed("grant-"));
    let names: Vec<_> = strings.iter().map(|(name, _)| name.as_str()).collect();
    for expected in [
        "grant-project-0",
        "grant-environment-0",
        "grant-program-0",
        "grant-held-0",
        "grant-until-0",
        "grant-uses-0",
        "grant-uses-1",
    ] {
        assert!(names.contains(&expected), "{expected} in {names:?}");
    }
    for (name, text) in &strings {
        assert!(!text.contains(MARKER) && !text.contains("4242"), "{name}");
        assert!(!text.contains("DB_PASSWORD"), "no key name on a grant row: {name}");
    }
    // The second Stop is the second grant's own.
    assert!(shown("grant-stop-0", cx) && shown("grant-stop-1", cx));
    click("grant-stop-1", cx);
    assert_eq!(*log.borrow(), ["stop-grant"]);
}

fn bind_state(root: &str) -> ViewState {
    let row = |alias: &str, keys: &[&str]| AliasRow {
        alias: alias.into(),
        keys: keys.iter().map(|key| (*key).to_owned()).collect(),
        state: AliasState::Unbound,
        bound: None,
    };
    ViewState {
        enabled: true,
        projects: vec![crate::access::ProjectRow {
            project: key(root),
            state: ProjectState::Ready,
            ready: 0,
            total: 1,
        }],
        opened: Some(ProjectAliases {
            state: ProjectState::Ready,
            rows: vec![row("mail_token", &["MAIL_TOKEN"])],
        }),
        home: Some(PathBuf::from("/synthetic/home")),
        ..Default::default()
    }
}

/// [FR-13] [FR-17] criterion 8: entry, field and use as three labelled steps and a one-line
/// summary. A suggestion fills the steps and saves nothing until **Save binding**.
#[gpui::test]
fn the_bind_panel_has_three_labelled_steps_a_summary_and_a_suggestion_that_saves_nothing(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("synthetic folder");
    let root = folder.path().canonicalize().expect("canonical folder");
    let root = root.to_str().expect("utf-8 path");
    let (panel, log, cx) = open(bind_state(root), cx);
    panel.update(cx, |panel, cx| {
        panel.opened = Some(key(root));
        cx.notify();
    });
    let row = AliasRow {
        alias: "mail_token".into(),
        keys: vec!["MAIL_TOKEN".into()],
        state: AliasState::Unbound,
        bound: None,
    };
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.open_picker(&row, window, cx)));
    // The matches and the suggestion come from the desktop with the next state.
    let entry = entry_id(5);
    let mut state = bind_state(root);
    state.matches = vec![(entry, "Mail account".into())];
    state.suggestion = Some(Suggestion {
        project: key("/synthetic/home/work/billing-jobs"),
        entry,
        title: "Mail account".into(),
        field: "Password".into(),
    });
    panel.update(cx, |panel, cx| panel.set_state(state, cx));
    draw(cx);
    assert_eq!(said(&panel, "picker-step-entry", cx).as_deref(), Some("1 Entry"));
    assert_eq!(said(&panel, "picker-step-field", cx).as_deref(), Some("2 Field"));
    assert_eq!(said(&panel, "picker-step-use", cx).as_deref(), Some("3 Use"));
    let tops: Vec<_> = [
        "picker-step-entry",
        "picker-step-field",
        "picker-step-use",
        "picker-summary",
        "picker-save",
    ]
    .iter()
    .map(|selector| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"))
            .top()
    })
    .collect();
    assert!(tops.is_sorted(), "{tops:?}");
    assert_eq!(
        said(&panel, "picker-summary", cx).as_deref(),
        Some("Choose an entry and one of its fields to see what MAIL_TOKEN will receive.")
    );
    assert_eq!(
        said(&panel, "picker-suggestion", cx).as_deref(),
        Some("Suggested: \u{201c}Mail account\u{201d} (Password) is bound to mail_token in billing-jobs.")
    );
    assert!(gate(&panel, "picker-save", cx).expect("gate").disabled);
    // Using the suggestion fills the steps. It does not save.
    click("picker-suggestion-use", cx);
    assert!(log.borrow().is_empty(), "nothing is bound by the suggestion");
    assert_eq!(
        said(&panel, "picker-summary", cx).as_deref(),
        Some("MAIL_TOKEN will receive Password of \u{201c}Mail account\u{201d}.")
    );
    assert!(!gate(&panel, "picker-save", cx).expect("gate").disabled);
    click("picker-save", cx);
    assert_eq!(*log.borrow(), ["bind mail_token Password"]);
}

/// [FR-17] criterion 10: **Pause** on the header and **Pause project** on a row, each with a
/// visible paused state and a **Resume** action.
#[gpui::test]
fn pause_and_pause_project_show_a_paused_state_and_a_resume_action(cx: &mut TestAppContext) {
    let state = |paused: bool, suspended: bool| ViewState {
        enabled: true,
        suspended,
        paused: if paused {
            vec![key("/synthetic/home/work/shop-api")]
        } else {
            vec![]
        },
        projects: vec![crate::access::ProjectRow {
            project: key("/synthetic/home/work/shop-api"),
            state: ProjectState::Ready,
            ready: 1,
            total: 1,
        }],
        home: Some(PathBuf::from("/synthetic/home")),
        ..Default::default()
    };
    let (panel, log, cx) = open(state(false, false), cx);
    // The project row.
    assert!(shown("project-pause-0", cx) && !shown("project-resume-0", cx) && !shown("project-paused-0", cx));
    click("project-pause-0", cx);
    assert_eq!(*log.borrow(), ["pause-project"]);
    panel.update(cx, |panel, cx| panel.set_state(state(true, false), cx));
    draw(cx);
    assert!(shown("project-paused-0", cx) && shown("project-resume-0", cx) && !shown("project-pause-0", cx));
    assert_eq!(said(&panel, "project-paused-0", cx).as_deref(), Some("Paused"));
    click("project-resume-0", cx);
    assert_eq!(log.borrow()[1], "resume-project");
    panel.update(cx, |panel, cx| panel.set_state(state(false, false), cx));
    // The header.
    assert!(shown("access-pause", cx) && shown("access-status-enabled", cx));
    click("access-pause", cx);
    assert_eq!(log.borrow()[2], "pause");
    panel.update(cx, |panel, cx| panel.set_state(state(false, true), cx));
    draw(cx);
    assert!(shown("access-status-paused", cx) && !shown("access-pause", cx) && !shown("access-status-enabled", cx));
    assert_eq!(
        said(&panel, "access-status-paused", cx).as_deref(),
        Some("Paused for this vault")
    );
    click("access-resume", cx);
    assert_eq!(log.borrow()[3], "resume");
}

/// [DES-UX]: the cards and the bind panel are built from the components of the table, and each
/// substitution is the one the journal records. This reads the sources, so a component swapped
/// for hand-built rows fails here.
#[test]
fn the_cards_and_the_bind_panel_use_the_library_components_of_the_ux_table() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/access");
    let read = |file: &str| std::fs::read_to_string(root.join(file)).expect("source");
    let needs = [
        ("ui/waiting.rs", "DescriptionList"),
        ("ui/waiting.rs", "table("),
        ("ui/waiting.rs", "Progress"),
        ("ui/timed.rs", "Alert"),
        ("ui/timed.rs", "Checkbox"),
        ("ui/timed.rs", "Input::new"),
        ("ui/bind.rs", "section_title"),
        ("ui/bind.rs", "Input::new"),
        ("ui/grants.rs", "table("),
        ("ui/report.rs", "table("),
        ("ui/report.rs", "group("),
        ("ui/projects.rs", "Tooltip"),
    ];
    for (file, component) in needs {
        assert!(read(file).contains(component), "{file} does not use {component}");
    }
}

fn first_mouse_click(selector: &'static str, cx: &mut VisualTestContext) {
    draw(cx);
    let position = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
        .center();
    // The click that brings a background window forward carries the first-mouse flag.
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position,
        modifiers: gpui::Modifiers::none(),
        click_count: 1,
        first_mouse: true,
    });
    cx.simulate_event(gpui::MouseUpEvent {
        button: gpui::MouseButton::Left,
        position,
        modifiers: gpui::Modifiers::none(),
        click_count: 1,
    });
    draw(cx);
}

/// Finding: every literal key is named, its text stays behind **Show**, and a vault-bound
/// value never appears.
#[gpui::test]
fn every_literal_key_is_named_and_its_text_is_shown_only_on_request_and_escaped(cx: &mut TestAppContext) {
    let mut card = run_card("/usr/bin/npm", &["test"], "/synthetic/home/work/shop-api");
    if let Some(run) = card.run.as_mut() {
        run.literals = vec![
            LiteralKey {
                key: "HTTPS_PROXY".into(),
                value: "proxy.synthetic.invalid".into(),
            },
            LiteralKey {
                key: "NOTE".into(),
                value: "a\nb\u{202e}c".into(),
            },
        ];
    }
    let (panel, _, cx) = open(waiting(card), cx);
    assert_eq!(
        said(&panel, "approval-literals", cx).as_deref(),
        Some("2 literal keys: HTTPS_PROXY, NOTE")
    );
    assert!(!shown("approval-literal-0", cx), "collapsed by default");
    click("approval-literals-show", cx);
    assert_eq!(
        said(&panel, "approval-literal-0", cx).as_deref(),
        Some("HTTPS_PROXY = \"proxy.synthetic.invalid\"")
    );
    let second = said(&panel, "approval-literal-1", cx).expect("second literal");
    assert!(second.contains("\\n") && second.contains("\\u{202e}"), "{second}");
    // Vault-bound values are rows of the key table, with a source and never a text.
    for index in 0..2 {
        let row = said(&panel, &format!("approval-source-{index}"), cx).expect("source");
        assert!(row.contains(" of \u{201c}"), "{row}");
    }
    click("approval-literals-show", cx);
    assert!(!shown("approval-literal-0", cx), "Hide closes it again");
}

/// Finding: the click that brings the window forward answers nothing.
#[gpui::test]
fn a_window_activating_click_cannot_allow_or_choose_a_time(cx: &mut TestAppContext) {
    let (_, log, cx) = open(plain_run(), cx);
    first_mouse_click("access-allow", cx);
    first_mouse_click("access-allow-for", cx);
    assert!(log.borrow().is_empty() && !shown("access-allow-for-panel", cx));
    click("access-allow-for", cx);
    first_mouse_click("access-lifetime-1h", cx);
    assert!(!shown("access-lifetime-selected-1h", cx));
    click("access-lifetime-1h", cx);
    first_mouse_click("access-allow-for-confirm", cx);
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
    click("access-allow-for-confirm", cx);
    assert_eq!(*log.borrow(), ["allow-for 3600 false"]);
    click("access-allow", cx);
    assert_eq!(*log.borrow(), ["allow-for 3600 false", "decide true"]);
}

/// Finding: a new card takes the focus off every control, so Enter answers nothing.
#[gpui::test]
fn a_new_card_moves_the_focus_to_the_screen_so_no_allow_control_keeps_it(cx: &mut TestAppContext) {
    let (panel, _, cx) = open(plain_run(), cx);
    // Give Allow once the focus, as a click or Tab would.
    cx.update(|window, cx| {
        let focus = panel.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    let mut next = plain_run();
    if let Some(card) = next.pending.as_mut() {
        card.id = ApprovalId(9);
    }
    panel.update(cx, |panel, cx| panel.set_state(next, cx));
    draw(cx);
    let on_root = cx.update(|window, cx| panel.read(cx).focus.is_focused(window));
    assert!(on_root, "the screen's root holds the focus after a new card");
}

/// Finding: the chosen time is stated, and the heading never promises a single use.
#[gpui::test]
fn the_timed_panel_states_the_end_and_the_use_limit_once_a_time_is_chosen(cx: &mut TestAppContext) {
    let (panel, _, cx) = open(plain_run(), cx);
    click("access-allow-for", cx);
    assert_eq!(said(&panel, "access-allow-for-chosen", cx), None);
    click("access-lifetime-1h", cx);
    let chosen = said(&panel, "access-allow-for-chosen", cx).expect("the choice is stated");
    assert!(
        chosen.starts_with("until ")
            && chosen.ends_with(", up to 400 uses")
            && chosen.len() == "until 14:32, up to 400 uses".len(),
        "{chosen}"
    );
    click("access-lifetime-15m", cx);
    assert!(said(&panel, "access-allow-for-chosen", cx).is_some_and(|text| text.ends_with(", up to 100 uses")));
}

/// Finding: a fill choice shows the user name beside the title, and a long title wraps.
#[gpui::test]
fn a_fill_choice_shows_the_user_name_and_wraps_a_long_title(cx: &mut TestAppContext) {
    let long = "A synthetic account title that is long enough to need several lines on a narrow card ".repeat(4);
    let [_, mut card, _] = other_cards();
    card.choices = vec![
        login(entry_id(1), "Shop", "alice\u{202e}@synthetic.invalid"),
        login(entry_id(2), &long, ""),
    ];
    let (panel, _, cx) = open(waiting(card), cx);
    let first = said(&panel, "access-login-text-0", cx).expect("first");
    assert_eq!(first, "Shop \u{b7} alice\\u{202e}@synthetic.invalid");
    assert_eq!(said(&panel, "access-login-text-1", cx), Some(display_text(&long)));
    let (short, tall) = (
        cx.debug_bounds("access-login-0").expect("first").size.height,
        cx.debug_bounds("access-login-1").expect("second").size.height,
    );
    assert!(tall > short * 1.5, "a long title wraps: {short:?} against {tall:?}");
}

/// Finding: letters that draw as nothing, and format characters, are escaped as visible text.
#[test]
fn invisible_and_blank_characters_are_escaped_as_visible_sequences() {
    for (c, shown) in [
        ('\u{3164}', "\\u{3164}"),
        ('\u{2800}', "\\u{2800}"),
        ('\u{115f}', "\\u{115f}"),
        ('\u{1160}', "\\u{1160}"),
        ('\u{ffa0}', "\\u{ffa0}"),
        ('\u{200b}', "\\u{200b}"),
        ('\u{200d}', "\\u{200d}"),
        ('\u{2060}', "\\u{2060}"),
        ('\u{feff}', "\\u{feff}"),
        ('\u{00ad}', "\\u{ad}"),
        ('\u{061c}', "\\u{61c}"),
        ('\u{200e}', "\\u{200e}"),
        ('\u{202e}', "\\u{202e}"),
        ('\u{2066}', "\\u{2066}"),
        ('\u{2069}', "\\u{2069}"),
    ] {
        assert_eq!(
            display_text(&format!("a{c}b")),
            format!("a{shown}b"),
            "U+{:04X}",
            u32::from(c)
        );
    }
    // Ordinary text, quotes and non-ASCII letters pass through.
    assert_eq!(display_text("caf\u{e9} \u{65e5}\u{672c}"), "caf\u{e9} \u{65e5}\u{672c}");
    assert_eq!(display_text("a\nb\\c"), "a\\nb\\\\c");
}

/// Finding: grant rows and the unlock report quote arguments as the card does and show the
/// project as a home-relative path.
#[test]
fn the_report_quotes_arguments_and_names_the_project_by_its_relative_path() {
    use crate::access::HeldRun;
    let run = HeldRun {
        project: key("/synthetic/home/work/shop-api"),
        program: "/usr/bin/cargo".into(),
        arguments: vec!["two words".into(), "a\u{202e}b".into()],
        count: 2,
        first: "2026-12-11T09:30:00.123Z".into(),
        last: "2026-12-11T09:31:00.123Z".into(),
        ended: None,
    };
    let rows = super::report::rows(&[run], Some(std::path::Path::new("/synthetic/home")));
    assert_eq!(rows[0].command, "/usr/bin/cargo \"two words\" \"a\\u{202e}b\"");
    assert_eq!(rows[0].project, "~/work/shop-api \u{b7} default");
}

/// At the default window size a run card with three bound keys keeps the confirming action of
/// **Allow for…** in view once a time is chosen: the person does not scroll to find it.
#[gpui::test]
fn the_confirming_action_of_a_timed_approval_is_visible_without_scrolling(cx: &mut TestAppContext) {
    let mut card = run_card("/usr/bin/printenv", &["APP_MODE"], "/synthetic/home/work/shop-api");
    if let Some(run) = card.run.as_mut() {
        run.values.push(value("DB_HOST", "db_host", "Shop database", "URL"));
    }
    let (_panel, _log, cx) = open(waiting(card), cx);
    // The screen below the window chrome of the real app: 752 points less its title and
    // toolbar rows.
    cx.simulate_resize(gpui::size(gpui::px(1120.), gpui::px(752. - 96.)));
    click("access-allow-for", cx);
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            draw(cx);
        }
    };
    let bottom = |cx: &mut VisualTestContext| {
        settle(cx);
        cx.debug_bounds("access-allow-for-confirm").expect("confirm").bottom()
    };
    let limit = gpui::px(752. - 96.);
    assert!(
        bottom(cx) <= limit,
        "opening leaves the confirming action below the window"
    );
    click("access-lifetime-15m", cx);
    assert!(shown("access-allow-for-chosen", cx), "the until line is kept");
    assert!(
        bottom(cx) <= limit,
        "choosing leaves the confirming action below the window: {:?}",
        bottom(cx)
    );
    assert!(shown("access-allow-for-title", cx) && shown("access-keep-keys", cx));
}

/// Only the visible card is drawn, but the count and a line under it tell the person how many
/// requests wait. [FR-14]
#[gpui::test]
fn requests_behind_the_visible_card_are_counted_and_named_under_it(cx: &mut TestAppContext) {
    let mut state = plain_run();
    state.behind = 1;
    let (panel, _log, cx) = open(state, cx);
    let said = |selector: &str, cx: &VisualTestContext| panel.read_with(cx, |panel, _| panel.text(selector));
    assert_eq!(said("access-waiting-title", cx).as_deref(), Some("Waiting for you (2)"));
    assert_eq!(said("access-count-waiting", cx).as_deref(), Some("2 requests"));
    assert_eq!(
        said("access-waiting-behind", cx).as_deref(),
        Some("1 more request is waiting behind this one.")
    );
    let mut state = plain_run();
    state.behind = 3;
    panel.update(cx, |panel, cx| panel.set_state(state, cx));
    draw(cx);
    assert_eq!(
        said("access-waiting-behind", cx).as_deref(),
        Some("3 more requests are waiting behind this one.")
    );
}
