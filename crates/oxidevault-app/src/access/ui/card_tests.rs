//! GPUI tests of the request cards, the grant controls, the bind panel and the pause controls
//! (task 7.4). Each drives the real [`Panel`] with a synthetic [`ViewState`] and asserts
//! structure, labels and the actions it emits. None compares a screenshot. The same controls
//! are driven against the real desktop in `tests/local_access_screen.rs`.
//!
//! Every name, path and entry here is synthetic, and no field value exists in this file.
// @see docs/specs/320-approvals/spec.md [FR-1] [FR-2]
// @see docs/specs/320-approvals/design.md [DES-OVR]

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
                Action::ConfirmProject(id) => format!("confirm {id}"),
                Action::DeclineProject(id) => format!("decline {id}"),
                Action::CancelScan => "cancel-scan".into(),
                Action::CopyScan(generation) => format!("copy-scan {generation}"),
                Action::DismissScan(generation) => format!("dismiss-scan {generation}"),
                Action::StopGrant(_) => "stop-grant".to_owned(),
                Action::Pause => "pause".to_owned(),
                Action::PauseProject(_) => "pause-project".to_owned(),
                Action::ResumeProject(_) => "resume-project".to_owned(),
                Action::Bind { alias, field, .. } => format!("bind {alias} {field}"),
                Action::AddGitHost { host, field, .. } => format!("add-git-host {host} {field}"),
                Action::RemoveGitHost { id, host } => format!("remove-git-host {id} {host}"),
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
        pairing: None,
        pairing_use: None,
        git: None,
        run: Some(RunSummary {
            program: program.into(),
            arguments: arguments.iter().map(|argument| (*argument).to_owned()).collect(),
            recipient: "Synthetic terminal (terminal, 0123)".into(),
            pairing_use: Some(oxidevault_access::protocol::PairingUse::Agent),
            masking: oxidevault_access::protocol::Masking::Full,
            program_changed: None,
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
        pairing: None,
        pairing_use: None,
        git: None,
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

// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]
/// A description list, then a table of key and source. Program,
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

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// Deny, Allow for… and Allow once, with Allow once the only filled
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

// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]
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

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// The box is unticked, names the keys that stay available, and the card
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

// @see docs/specs/320-approvals/spec.md [FR-6]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
/// A fill card, a pairing card and a workflow-status card never offer a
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

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// Every string on a grant row, none a value, and **Stop** on each row.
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
        masking: oxidevault_access::protocol::Masking::Captured,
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

fn git_card(path: Option<&str>) -> PromptSummary {
    PromptSummary {
        id: ApprovalId(11),
        heading: "Give a Git credential once?".into(),
        details: vec![],
        choices: vec![],
        project: None,
        environment: None,
        pairing: None,
        pairing_use: None,
        run: None,
        git: Some(crate::access::GitSummary {
            host: "Git.example.com:8443".into(),
            path: path.map(str::to_owned),
            entry: "Example\u{202e}Login".into(),
            field: "Password".into(),
            recipient: "Synthetic terminal (Terminal · 01234567)".into(),
            pairing_use: Some(oxidevault_access::protocol::PairingUse::Person),
        }),
    }
}

// @see docs/specs/420-git-helper/spec.md [FR-3]
// @see docs/specs/420-git-helper/design.md [DES-REPLY]
/// The card labels the host and the path as the requester's, names the source, says
/// what it cannot verify and who receives the value, and offers no time.
#[gpui::test]
fn the_git_card_labels_what_the_requester_said_and_offers_one_answer_only(cx: &mut TestAppContext) {
    let (panel, log, cx) = open(waiting(git_card(Some("synthetic-org/repo\u{2066}.git"))), cx);
    let text = |selector: &str, cx: &VisualTestContext| said(&panel, selector, cx).unwrap_or_default();
    assert_eq!(text("approval-git-host", cx), "Git.example.com:8443");
    assert_eq!(text("approval-git-host-from", cx), "from the requester");
    assert_eq!(text("approval-git-path-from", cx), "from the requester");
    // Text that could reorder the card is escaped, the requester's and the vault's alike.
    for selector in ["approval-git-path", "approval-git-source"] {
        let shown = text(selector, cx);
        assert!(oxidevault_access::protocol::displayable(&shown), "{shown}");
        assert!(shown.contains("\\u{20"), "{shown}");
    }
    assert!(text("approval-git-source", cx).starts_with("Password of \u{201c}Example"));
    assert!(text("approval-recipient", cx).starts_with("Synthetic terminal"));
    assert_eq!(text("approval-use", cx), "person");
    let disclosure = text("approval-disclosure", cx);
    assert!(disclosure.contains("requester receives") && disclosure.contains("Any program"));
    assert!(disclosure.contains("user name"));
    let unverified = text("approval-git-unverified", cx);
    for part in ["cannot verify", "operation", "repository"] {
        assert!(unverified.contains(part), "{part}: {unverified}");
    }
    for absent in ["access-allow-for", "access-allow-for-panel", "access-keep"] {
        assert!(!shown(absent, cx), "{absent}");
    }
    assert_eq!(text("access-allow-label", cx), "Allow once");
    click("access-deny", cx);
    click("access-allow", cx);
    assert_eq!(*log.borrow(), ["decide false", "decide true"]);

    // No path was sent, so the card has no repository row at all.
    let (panel, _, cx) = open(waiting(git_card(None)), cx);
    assert!(shown("approval-git-host", cx) && !shown("approval-git-path", cx));
    assert!(said(&panel, "approval-git-path", cx).is_none());
}

fn git_state() -> ViewState {
    let row = |id: &str, host: &str, title: Option<&str>, state: AliasState| GitHostRow {
        entry: None,
        id: id.into(),
        host: host.into(),
        field: "Password".into(),
        title: title.map(str::to_owned),
        state,
    };
    ViewState {
        enabled: true,
        git_hosts: vec![
            row("g1", "git.example.com", Some("Example Login"), AliasState::Ready),
            row("g2", "git.example.com:443", None, AliasState::EntryExpired),
        ],
        ..Default::default()
    }
}

// @see docs/specs/420-git-helper/spec.md [FR-3]
// @see docs/specs/420-git-helper/design.md [DES-REPLY]
/// Each Git host is listed with its source and state, and is removed only after the
/// confirmation that names it.
#[gpui::test]
fn a_git_host_is_listed_with_its_state_and_removed_after_a_confirmation(cx: &mut TestAppContext) {
    let (panel, log, cx) = open(git_state(), cx);
    assert_eq!(said(&panel, "git-host-0", cx).as_deref(), Some("git.example.com"));
    assert_eq!(
        said(&panel, "git-host-gives-0", cx).as_deref(),
        Some("Password of \u{201c}Example Login\u{201d}")
    );
    assert_eq!(
        said(&panel, "git-host-gives-1", cx).as_deref(),
        Some("Password of an entry that is not available")
    );
    assert!(shown("git-host-state-0-ready", cx) && shown("git-host-state-1-entry-expired", cx));
    click("git-host-remove-1", cx);
    let body = panel.read_with(cx, |panel, _| panel.confirmation().map(|(_, body, _)| body.to_owned()));
    assert!(body.is_some_and(|body| body.contains("git.example.com:443")));
    click("access-confirm-cancel", cx);
    assert!(log.borrow().is_empty(), "nothing is removed without the confirmation");
    click("git-host-remove-1", cx);
    click("access-confirm-ok", cx);
    assert_eq!(*log.borrow(), ["remove-git-host g2 git.example.com:443"]);
}

// @see docs/specs/420-git-helper/spec.md [FR-3]
// @see docs/specs/420-git-helper/design.md [DES-REPLY]
/// The form takes a host, an entry and a field, says what is missing, refuses a
/// duplicate in any case and keeps a named port apart.
#[gpui::test]
fn the_git_host_form_says_what_is_missing_and_refuses_a_duplicate(cx: &mut TestAppContext) {
    let (panel, log, cx) = open(git_state(), cx);
    click("git-host-add", cx);
    let host = |text: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.git_host.update(cx, |input, cx| input.set_value(text, window, cx));
                cx.notify();
            });
        });
        draw(cx);
        gate(&panel, "git-save", cx).expect("gate").reason
    };
    for text in [
        "",
        "https://git.example.net",
        "git.example.net/path",
        "git.example.net:0443",
    ] {
        assert!(host(text, cx).starts_with("Enter the host"), "{text}");
    }
    assert!(host("GIT.example.com", cx).contains("already"));
    assert!(host("Git.example.com:8443", cx).contains("Choose an entry"));
    // The query asks for matches, then for the fields of the chosen entry.
    let query = |cx: &mut VisualTestContext| panel.read_with(cx, super::Panel::query);
    assert_eq!(query(cx).search.as_deref(), Some(""));
    let entry = entry_id(6);
    let mut state = git_state();
    state.matches = vec![(entry, "Example Login".into())];
    panel.update(cx, |panel, cx| panel.set_state(state, cx));
    click("git-entry-0", cx);
    assert!(query(cx).search.is_none() && query(cx).entry == Some(entry));
    assert!(
        gate(&panel, "git-save", cx).expect("gate").disabled,
        "no field is known yet"
    );
    let mut state = git_state();
    state.fields = Some(Ok(vec![
        "Password".into(),
        "Synthetic token".into(),
        "URL".into(),
        "UserName".into(),
    ]));
    panel.update(cx, |panel, cx| panel.set_state(state, cx));
    // The password is preselected. The user name and the address are not offered.
    assert!(shown("git-field-selected-0", cx) && shown("git-field-1", cx));
    assert!(!shown("git-field-2", cx) && !shown("git-field-3", cx));
    click("git-field-1", cx);
    assert!(!gate(&panel, "git-save", cx).expect("gate").disabled);
    assert!(log.borrow().is_empty());
    click("git-save", cx);
    assert_eq!(*log.borrow(), ["add-git-host git.example.com:8443 Synthetic token"]);
    // The form stays until the desktop stored the host.
    assert!(shown("git-save", cx));
    panel.update(cx, Panel::git_host_saved);
    assert!(!shown("git-save", cx) && shown("git-host-add", cx));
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

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
/// Entry, field and use as three labelled steps and a one-line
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

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
/// **Pause** on the header and **Pause project** on a row, each with a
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

// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]
/// The cards and the bind panel are built from the components of the table, and each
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

// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]
/// A new card puts the keyboard focus on **Deny**, so no allow control keeps the
/// focus of the card before it and Enter on a fresh card can only refuse.
#[gpui::test]
fn a_new_card_puts_the_focus_on_deny_so_no_allow_control_keeps_it(cx: &mut TestAppContext) {
    let (panel, _, cx) = open(plain_run(), cx);
    assert!(
        cx.update(|window, cx| panel.read(cx).deny.is_focused(window)),
        "Deny holds the focus"
    );
    // Give the screen's root the focus, as a click on the background would.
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
    assert!(
        cx.update(|window, cx| panel.read(cx).deny.is_focused(window)),
        "Deny holds the focus after a new card"
    );
}

// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]
/// Enter on the card that has just appeared denies it and nothing else.
#[gpui::test]
fn enter_on_a_fresh_card_denies_it(cx: &mut TestAppContext) {
    let (_, log, cx) = open(plain_run(), cx);
    press_key("enter", cx);
    assert_eq!(*log.borrow(), ["decide false"]);
}

fn press_key(key: &'static str, cx: &mut VisualTestContext) {
    // The button activates on the key going down and up, as the toolkit's own tests drive it.
    let keystroke = gpui::Keystroke::parse(key).expect("key");
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    draw(cx);
}

#[gpui::test]
fn offscreen_approval_requires_returning_to_the_button(cx: &mut TestAppContext) {
    for timed in [false, true] {
        let card = run_card(
            "/synthetic/example",
            &["long argument ".repeat(130).as_str()],
            "/synthetic/project",
        );
        let (panel, log, cx) = open(waiting(card), cx);
        cx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
        draw(cx);
        draw(cx);
        let selector = if timed {
            click("access-allow-for", cx);
            click("access-lifetime-15m", cx);
            "access-allow-for-confirm"
        } else {
            "access-allow"
        };
        assert!(cx.update(|window, cx| panel.read(cx).deny.is_focused(window)));
        cx.simulate_keystrokes("tab tab");
        draw(cx);
        assert!(cx.update(|window, cx| panel.read(cx).allow_once.is_focused(window)));
        if timed {
            // Keep working after lock, four presets, Custom, then the timed confirmation.
            assert!(shown("access-lifetime-selected-15m", cx));
            cx.simulate_keystrokes("tab tab tab tab tab tab tab");
            draw(cx);
        }
        let focused = cx.update(|window, cx| window.focused(cx).expect("approval focus"));
        let view = cx.debug_bounds("local-access-panel").expect("screen");
        cx.simulate_keystrokes("pageup");
        draw(cx);
        draw(cx);
        assert!(cx.debug_bounds(selector).expect("offscreen action").top() > view.bottom());
        for key in ["enter", "space"] {
            press_key(key, cx);
            assert!(log.borrow().is_empty(), "{selector} answered offscreen on {key}");
        }
        cx.simulate_keystrokes("pagedown");
        draw(cx);
        assert!(cx.update(|window, _| focused.is_focused(window)));
        let action = cx.debug_bounds(selector).expect("visible action");
        assert!(view.contains(&action.origin) && view.contains(&action.bottom_right()));
        assert!(log.borrow().is_empty());
        press_key("enter", cx);
        assert_eq!(
            *log.borrow(),
            [if timed { "allow-for 900 false" } else { "decide true" }]
        );
    }
}

#[gpui::test]
fn long_request_keeps_decisions_reachable_across_resizes(cx: &mut TestAppContext) {
    use gpui_component::{Theme, ThemeMode};

    let project = format!("/synthetic/{}", "long-project-name/".repeat(42));
    let card = run_card(
        "/synthetic/example",
        &["a long argument ".repeat(50).as_str()],
        &project,
    );
    let (panel, log, cx) = open(waiting(card), cx);
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        cx.update(|_, cx| Theme::change(mode, None, cx));
        for (width, height) in [(800., 600.), (960., 720.), (1120., 720.)] {
            cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
            draw(cx);
            draw(cx);
            let view = cx.debug_bounds("local-access-panel").expect("screen");
            let card = cx.debug_bounds("access-pending").expect("same request");
            assert!(card.size.height > view.size.height);
            assert_eq!(said(&panel, "approval-project", cx), Some(display_text(&project)));
            let [deny, timed, once] = ["access-deny", "access-allow-for", "access-allow"].map(|selector| {
                let button = cx.debug_bounds(selector).expect("decision");
                assert!(
                    view.contains(&button.origin) && view.contains(&button.bottom_right()),
                    "{selector} {button:?} in {view:?}"
                );
                button
            });
            assert!(deny.right() <= timed.left() && timed.right() <= once.left());
            assert!(cx.update(|window, cx| panel.read(cx).deny.is_focused(window)));
            cx.simulate_keystrokes("tab");
            assert!(cx.update(|window, cx| panel.read(cx).allow_for.is_focused(window)));
            cx.simulate_keystrokes("tab");
            assert!(cx.update(|window, cx| panel.read(cx).allow_once.is_focused(window)));
            cx.simulate_keystrokes("shift-tab shift-tab");
            assert!(cx.update(|window, cx| panel.read(cx).deny.is_focused(window)));
            assert!(log.borrow().is_empty());
        }
    }
    cx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
    draw(cx);
    draw(cx);
    // Redrawing while reading must not pull the command back out of view.
    let before = cx.debug_bounds("approval-program").expect("program");
    cx.simulate_keystrokes("pageup");
    draw(cx);
    draw(cx);
    assert!(cx.debug_bounds("approval-program").expect("program").top() > before.top());
    cx.simulate_keystrokes("pagedown");
    draw(cx);
    cx.simulate_keystrokes("tab");
    press_key("enter", cx);
    assert!(shown("access-allow-for-open", cx));
    cx.simulate_keystrokes("shift-tab");
    click("access-allow-for", cx);
    assert!(!shown("access-allow-for-open", cx));
    click("access-allow-for", cx);
    assert!(shown("access-allow-for-open", cx));
    click("access-allow-for", cx);
    assert!(log.borrow().is_empty());
    press_key("enter", cx);
    assert_eq!(*log.borrow(), ["decide false"]);
}

// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]
/// A card that arrives while the person types in a text field does not take the
/// focus from it. The conflict is settled in favour of the typing: the card waits for the
/// pointer or Tab, and the half-second guard on Allow once still holds.
#[gpui::test]
fn a_new_card_does_not_take_the_focus_from_a_text_field(cx: &mut TestAppContext) {
    use gpui::Focusable as _;
    let (panel, _, cx) = open(
        ViewState {
            enabled: true,
            ..Default::default()
        },
        cx,
    );
    cx.update(|window, cx| {
        let field = panel.read(cx).pair_label.read(cx).focus_handle(cx);
        window.focus(&field, cx);
    });
    draw(cx);
    panel.update(cx, |panel, cx| panel.set_state(plain_run(), cx));
    draw(cx);
    let (typing, deny) = cx.update(|window, cx| {
        let panel = panel.read(cx);
        (
            panel.pair_label.read(cx).focus_handle(cx).is_focused(window),
            panel.deny.is_focused(window),
        )
    });
    assert!(typing && !deny, "the field keeps the focus");
    // The next card arrives while the field still has it.
    let mut next = plain_run();
    if let Some(card) = next.pending.as_mut() {
        card.id = ApprovalId(11);
    }
    panel.update(cx, |panel, cx| panel.set_state(next, cx));
    draw(cx);
    assert!(cx.update(|window, cx| panel.read(cx).pair_label.read(cx).focus_handle(cx).is_focused(window)));
}

/// A state with setup completed, so the guide is closed, and one run card.
fn settled_run() -> ViewState {
    use crate::access::{ClientRow, HistoryOperation, HistoryOutcome, HistoryRow, ProjectRow, ProjectState};
    let mut state = plain_run();
    state.clients = vec![ClientRow {
        id: "0123456789abcdef".into(),
        role: oxidevault_access::protocol::Role::Terminal,
        label: "Synthetic terminal".into(),
        created: Some("2026-12-10T09:30:00Z".into()),
        client_label: None,
        pause: None,
        pairing_use: None,
        last_request: None,
        record_from: None,
    }];
    state.projects = vec![ProjectRow {
        project: key("/synthetic/home/work/shop-api"),
        state: ProjectState::Ready,
        ready: 2,
        total: 2,
    }];
    state.history = vec![HistoryRow {
        time: "2026-12-11T09:30:00Z".into(),
        operation: HistoryOperation::Run,
        caller: "Synthetic terminal".into(),
        project: None,
        client: None,
        scope: "synthetic".into(),
        environment: None,
        outcome: HistoryOutcome::Delivered,
        receipt: Some("received".into()),
    }];
    state
}

fn card_buttons(cx: &mut VisualTestContext) -> Vec<gpui::Bounds<gpui::Pixels>> {
    draw(cx);
    ["access-deny", "access-allow-for", "access-allow"]
        .map(|selector| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector}"))
        })
        .to_vec()
}

#[test]
fn access_speech_omits_the_request_and_error_text() {
    for (text, failed, expected) in [
        ("Denied: synthetic marker.", false, "Request denied."),
        ("Denied the request.", false, "Request denied."),
        (
            "Error synthetic marker",
            true,
            "Local access action failed. Review the message.",
        ),
        ("Enabled synthetic marker", false, "Local access updated."),
    ] {
        let notice = super::Notice {
            text: text.into(),
            failed,
        };
        assert_eq!(notice.spoken(), expected);
        let crate::notify_ui::Notice::Result { spoken, .. } = notice.into_notification() else {
            panic!("result")
        };
        assert_eq!(spoken, Some(expected));
    }
}

#[gpui::test]
fn access_announcements_change_once_per_decision_and_stay_quiet_during_countdown(cx: &mut TestAppContext) {
    let (panel, _, cx) = open(settled_run(), cx);
    let mut sequence = panel.read_with(cx, |panel, _| panel.notice_sequence);
    for (failed, expected) in [
        (false, "Request denied."),
        (false, "Request denied."),
        (true, "Local access action failed. Review the message."),
    ] {
        panel.update(cx, |panel, cx| {
            panel.set_notice(
                Some(Notice {
                    text: "Denied: synthetic-private-label.".into(),
                    failed,
                }),
                cx,
            );
        });
        sequence += 1;
        draw(cx);
        for seconds in [15, 14, 13] {
            let mut state = settled_run();
            state.remaining = Some(Duration::from_secs(seconds));
            panel.update(cx, |panel, cx| panel.set_state(state, cx));
            draw(cx);
            panel.read_with(cx, |panel, _| {
                assert_eq!(panel.notice_sequence, sequence);
                assert!(!panel.notice_pending);
                assert_eq!(panel.notice.as_ref().expect("decision").spoken(), expected);
            });
        }
    }
    panel.update(cx, |panel, cx| panel.set_notice(None, cx));
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(panel.notice.is_none());
        assert_eq!(panel.notice_sequence, sequence);
    });
}

// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]
/// While a card is shown its buttons keep their bounds when a notice appears and
/// goes, a second approval and a project request arrive, and the setup guide opens. At the
/// smallest widths too, where a wrapped header or notice would show first.
#[gpui::test]
fn a_cards_buttons_keep_their_bounds_through_a_notice_a_second_card_and_the_guide(cx: &mut TestAppContext) {
    use crate::access::ProjectRequest;
    for width in [620., 830., 1120.] {
        let (panel, _, cx) = open(settled_run(), cx);
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(2600.)));
        let before = card_buttons(cx);
        let held = |step: &str, cx: &mut VisualTestContext| {
            assert_eq!(card_buttons(cx), before, "width {width}: {step}");
        };
        panel.update(cx, |panel, cx| {
            panel.set_notice(
                Some(Notice {
                    text: "Stopped the synthetic grant, and a second sentence that is long enough to wrap onto \
                           more than one line at the narrowest width of the screen."
                        .into(),
                    failed: false,
                }),
                cx,
            );
        });
        assert!(shown("access-notice", cx));
        held("a notice appears", cx);
        panel.update(cx, |panel, cx| panel.set_notice(None, cx));
        held("the notice goes", cx);
        let mut second = settled_run();
        second.behind = 2;
        second.project_requests = vec![ProjectRequest {
            offer: None,
            id: 5,
            project: key("/synthetic/home/work/other"),
            client: "Synthetic terminal".into(),
            remaining: Duration::from_secs(40),
        }];
        panel.update(cx, |panel, cx| panel.set_state(second, cx));
        assert!(shown("project-request-0", cx) && shown("access-waiting-behind", cx));
        held("a second card arrives", cx);
        assert!(!shown("access-guide", cx), "setup is complete, so the guide is closed");
        click("access-guide-show", cx);
        assert!(shown("access-guide", cx));
        held("the setup guide opens", cx);
    }
}

// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]
/// When the first card is a project request, an approval that arrives later is
/// drawn below it, so the request's buttons do not move.
#[gpui::test]
fn a_later_approval_is_drawn_below_an_earlier_project_request(cx: &mut TestAppContext) {
    use crate::access::ProjectRequest;
    let mut state = ViewState {
        enabled: true,
        ..Default::default()
    };
    state.project_requests = vec![ProjectRequest {
        offer: None,
        id: 5,
        project: key("/synthetic/home/work/other"),
        client: "Synthetic terminal".into(),
        remaining: Duration::from_secs(40),
    }];
    let (panel, _, cx) = open(state, cx);
    draw(cx);
    let before = cx.debug_bounds("project-request-add-0").expect("add");
    let mut next = plain_run();
    next.project_requests = vec![ProjectRequest {
        offer: None,
        id: 5,
        project: key("/synthetic/home/work/other"),
        client: "Synthetic terminal".into(),
        remaining: Duration::from_secs(40),
    }];
    panel.update(cx, |panel, cx| panel.set_state(next, cx));
    draw(cx);
    assert_eq!(cx.debug_bounds("project-request-add-0"), Some(before));
    assert!(
        cx.debug_bounds("access-deny").expect("deny").top() > before.bottom(),
        "the approval is below the request"
    );
}

// @see docs/specs/320-approvals/spec.md [FR-6]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
/// Choosing a login on a fill card moves neither Allow once nor Deny, and
/// a single matching login is chosen at once but still needs Allow once.
#[gpui::test]
fn choosing_a_login_moves_no_button_and_one_match_is_chosen_but_not_allowed(cx: &mut TestAppContext) {
    let [_, card, _] = other_cards();
    let (panel, log, cx) = open(waiting(card), cx);
    let fill_buttons = |cx: &mut VisualTestContext| {
        draw(cx);
        ["access-deny", "access-allow", "access-login-0", "access-login-1"]
            .map(|selector| cx.debug_bounds(selector).expect(selector))
            .to_vec()
    };
    for width in [620., 1100.] {
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(2600.)));
        let before = fill_buttons(cx);
        click("access-login-1", cx);
        let after = fill_buttons(cx);
        assert_eq!(&before[..2], &after[..2], "width {width}: Deny and Allow once stay put");
        assert_eq!(before[2..], after[2..], "the choices keep their size too");
        click("access-login-0", cx);
        assert_eq!(&before[..2], &fill_buttons(cx)[..2]);
        assert!(log.borrow().is_empty());
    }
    let [_, mut one, _] = other_cards();
    one.choices.truncate(1);
    one.id = ApprovalId(12);
    panel.update(cx, |panel, cx| panel.set_state(waiting(one), cx));
    assert!(shown("access-login-selected-0", cx), "the only match is chosen");
    let ready = gate(&panel, "access-allow", cx).expect("gate");
    assert!(ready.reason.is_empty() || ready.reason.contains("moment"), "{ready:?}");
    assert!(log.borrow().is_empty(), "choosing is not allowing");
    // Two matches still choose nothing in advance.
    let [_, two, _] = other_cards();
    let mut two = waiting(two);
    if let Some(card) = two.pending.as_mut() {
        card.id = ApprovalId(13);
    }
    panel.update(cx, |panel, cx| panel.set_state(two, cx));
    assert!(!shown("access-login-selected-0", cx) && !shown("access-login-selected-1", cx));
}

// @see docs/specs/320-approvals/spec.md [FR-6]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
/// With one match, only Allow once answers, with that login.
#[gpui::test]
fn the_single_match_is_allowed_only_by_allow_once(cx: &mut TestAppContext) {
    let [_, mut one, _] = other_cards();
    one.choices.truncate(1);
    let (panel, _, cx) = open(waiting(one), cx);
    let seen = Rc::new(RefCell::new(None));
    let sink = seen.clone();
    cx.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &Action, _| {
            if let Action::Decide { allow, login, .. } = event {
                *sink.borrow_mut() = Some((*allow, *login));
            }
        })
        .detach();
    });
    cx.executor().advance_clock(ALLOW_GUARD);
    panel.update(cx, |panel, cx| {
        panel.state.allow_guarded = false;
        cx.notify();
    });
    assert!(seen.borrow().is_none());
    click("access-allow", cx);
    assert_eq!(*seen.borrow(), Some((true, Some(entry_id(1)))));
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// After a duration is chosen its confirm button is beside the choices and inside
/// the window at the smallest sizes, and it is not the focused control.
#[gpui::test]
fn the_confirm_button_is_beside_the_choices_and_inside_the_smallest_window(cx: &mut TestAppContext) {
    for (width, height) in [(620., 1100.), (830., 656.), (960., 720.), (1120., 656.)] {
        let mut card = run_card("/usr/bin/printenv", &["APP_MODE"], "/synthetic/home/work/shop-api");
        if let Some(run) = card.run.as_mut() {
            run.values.push(value("DB_HOST", "db_host", "Shop database", "URL"));
        }
        let (panel, _, cx) = open(waiting(card), cx);
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
        click("access-allow-for", cx);
        click("access-lifetime-15m", cx);
        for _ in 0..4 {
            draw(cx);
        }
        let confirm = cx.debug_bounds("access-allow-for-confirm").expect("confirm");
        let row = cx.debug_bounds("access-lifetime-row").expect("the row of choices");
        let choice = cx.debug_bounds("access-lifetime-15m").expect("a choice");
        assert!(
            row.contains(&confirm.center()) && confirm.top() >= row.top() && confirm.bottom() <= row.bottom(),
            "{width}: the confirm button is in the row of the choices: {confirm:?} in {row:?}"
        );
        assert!(
            (confirm.center().y - choice.center().y).abs() <= choice.size.height * 2.,
            "{width}: beside the choices, at most one wrapped line away"
        );
        // At 620 points wide the card alone is taller than 656 points, so that width is tried
        // in a taller window. The button is held to the window at every size listed.
        let window = gpui::Bounds::new(
            gpui::point(gpui::px(0.), gpui::px(0.)),
            gpui::size(gpui::px(width), gpui::px(height)),
        );
        assert!(
            window.contains(&confirm.origin) && window.contains(&confirm.bottom_right()),
            "{width}x{height}: inside the window: {confirm:?}"
        );
        if height >= 720. {
            let keep = cx.debug_bounds("access-keep").expect("keep-after-lock control");
            assert!(
                window.contains(&keep.origin) && window.contains(&keep.bottom_right()),
                "{width}x{height}: {keep:?}"
            );
        }
        // The label states the time and the card's expiry text is unchanged.
        assert!(said(&panel, "approval-remaining", cx).is_some_and(|text| text == "Expires in 51 s"));
        // Choosing a time and showing the confirm button leave the focus on Deny.
        assert!(
            cx.update(|window, cx| panel.read(cx).deny.is_focused(window)),
            "{width}"
        );
    }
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
        run.program_changed = Some(750);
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

// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]
/// Only the visible card is drawn, but the count and a line under it tell the person how many
/// requests wait.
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

fn synthetic_repository(head: &str) -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path().canonicalize().expect("canonical");
    std::fs::create_dir_all(root.join(".git")).expect("git dir");
    std::fs::write(root.join(".git/HEAD"), head).expect("head");
    (temp, root)
}

// @see docs/specs/310-project-bindings/spec.md [FR-4]
// @see docs/specs/310-project-bindings/design.md [DES-COPY]
/// A run card from a linked worktree names the worktree and branch, labelled as read
/// from the folder, and escapes what the folder says.
#[gpui::test]
fn a_run_card_shows_the_worktree_and_branch_read_from_the_folder_escaped(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path().canonicalize().expect("canonical");
    let (main, project) = (root.join("main"), root.join("feature-tree"));
    let admin = main.join(".git/worktrees/feature-tree");
    std::fs::create_dir_all(&admin).unwrap();
    std::fs::write(admin.join("HEAD"), "ref: refs/heads/feat/x\u{202e}y\n").unwrap();
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
    let card = run_card("/usr/bin/npm", &["test"], &project.display().to_string());
    let (panel, _, cx) = open(waiting(card), cx);
    let row = said(&panel, "approval-checkout", cx).expect("the row");
    assert_eq!(row, "Worktree feature-tree \u{b7} branch feat/x\\u{202e}y");
    let note = said(&panel, "approval-checkout-note", cx).expect("the label");
    assert!(note.starts_with("Read from the project folder"), "{note}");
    assert!(shown("approval-checkout", cx));
}

// @see docs/specs/310-project-bindings/spec.md [FR-4]
// @see docs/specs/310-project-bindings/design.md [DES-COPY]
/// A folder that is not a repository shows neither the worktree nor the branch, nor
/// the label. The same for a malformed head and for a card that has no folder.
#[gpui::test]
fn a_folder_that_is_not_a_repository_shows_no_checkout_row(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path().canonicalize().expect("canonical");
    let card = run_card("/usr/bin/npm", &["test"], &root.display().to_string());
    let (panel, _, cx) = open(waiting(card), cx);
    assert!(!shown("approval-checkout", cx) && !shown("approval-checkout-note", cx));
    assert!(said(&panel, "approval-checkout", cx).is_none());
    let (_keep, malformed) = synthetic_repository(&"ref: refs/heads/x".repeat(200));
    let mut next = waiting(run_card("/usr/bin/npm", &["test"], &malformed.display().to_string()));
    if let Some(card) = next.pending.as_mut() {
        card.id = ApprovalId(21);
    }
    panel.update(cx, |panel, cx| panel.set_state(next, cx));
    assert!(!shown("approval-checkout", cx), "a huge head shows nothing");
    let [_, fill, _] = other_cards();
    panel.update(cx, |panel, cx| panel.set_state(waiting(fill), cx));
    assert!(!shown("approval-checkout", cx), "a fill card has no folder");
}

// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]
/// The row is there from the card's first frame, so it never moves a button later.
#[gpui::test]
fn the_checkout_row_is_in_the_first_frame_of_its_card(cx: &mut TestAppContext) {
    let (_keep, root) = synthetic_repository("ref: refs/heads/main\n");
    let card = run_card("/usr/bin/npm", &["test"], &root.display().to_string());
    let (_panel, _, cx) = open(waiting(card), cx);
    let before = card_buttons(cx);
    draw(cx);
    draw(cx);
    assert_eq!(card_buttons(cx), before);
    assert!(shown("approval-checkout", cx));
}

#[gpui::test]
fn pairing_comparison_is_unavailable_behind_a_cover_or_confirmation(cx: &mut TestAppContext) {
    let (panel, log, cx) = open(
        ViewState {
            enabled: true,
            pairing_code: Some("123456".into()),
            ..Default::default()
        },
        cx,
    );
    let available = |cx: &VisualTestContext| panel.read_with(cx, |panel, _| panel.pairing_code().is_some());
    assert!(available(cx));
    // The idle cover preserves the panel without drawing another frame of it.
    panel.update(cx, |panel, _| panel.covered = true);
    assert!(!available(cx));
    panel.update(cx, |panel, cx| {
        panel.covered = false;
        panel.request_removal(
            Action::Revoke {
                id: "sample-id".into(),
                label: "sample".into(),
            },
            cx,
        );
    });
    assert!(shown("access-confirm", cx));
    assert!(!available(cx));
    cx.simulate_keystrokes("escape");
    assert!(!shown("access-confirm", cx));
    assert!(available(cx));
    assert!(log.borrow().is_empty());
}

#[gpui::test]
fn pairing_comparison_requires_the_current_code_in_the_rendered_panel(cx: &mut TestAppContext) {
    let state = |code: Option<&str>| ViewState {
        enabled: true,
        pairing_code: code.map(str::to_owned),
        ..Default::default()
    };
    let (panel, _, cx) = open(state(Some("123456")), cx);
    let matches =
        |code: &str, cx: &VisualTestContext| panel.read_with(cx, |panel, _| panel.pairing_code() == Some(code));
    assert!(shown("pairing-code", cx));
    assert!(matches("123456", cx));
    assert!(!matches("654321", cx));

    // A matching code can still be in the tree while the panel clips the line.
    let line = cx.debug_bounds("pairing-code").expect("comparison");
    cx.simulate_resize(gpui::size(gpui::px(1100.), line.center().y));
    draw(cx);
    let view = cx.debug_bounds("local-access-panel").expect("screen");
    let clipped = cx.debug_bounds("pairing-code").expect("comparison still in layout");
    assert!(clipped.bottom() > view.bottom());
    assert!(!matches("123456", cx));
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(2600.)));
    draw(cx);
    assert!(matches("123456", cx));

    // Once the guide is complete only the Clients tab draws the comparison.
    panel.update(cx, |panel, cx| {
        panel.setup_done = true;
        panel.select_tab(Tab::Projects, cx);
        cx.notify();
    });
    assert!(!shown("pairing-code", cx));
    assert!(!matches("123456", cx));
    panel.update(cx, |panel, cx| panel.select_tab(Tab::Clients, cx));
    assert!(shown("pairing-code", cx));
    assert!(matches("123456", cx));

    panel.update(cx, |panel, cx| {
        panel.set_state(state(Some("654321")), cx);
        assert!(panel.pairing_code().is_none(), "replacement has not been drawn yet");
    });
    assert!(shown("pairing-code", cx));
    assert!(!matches("123456", cx));
    assert!(matches("654321", cx));
    panel.update(cx, |panel, cx| panel.set_state(state(None), cx));
    assert!(!shown("pairing-code", cx));
    assert!(!matches("654321", cx));
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// A pairing card says **Pair** and how long the pairing lasts, true of every
/// browser. Run and fill cards keep **Allow once**. The client's label decides nothing.
#[gpui::test]
fn a_pairing_card_says_pair_and_how_long_it_lasts_and_the_other_cards_keep_allow_once(cx: &mut TestAppContext) {
    use oxidevault_access::protocol::Role;
    for (role, label) in [
        (Role::Browser, "firefox"),
        (Role::Browser, "chromium"),
        (Role::Browser, "not-a-known-browser\u{202e}"),
        (Role::Terminal, "firefox"),
    ] {
        let [mut pair, _, _] = other_cards();
        pair.details[0] = label.to_owned();
        pair.pairing = Some(role);
        let (panel, _, cx) = open(waiting(pair), cx);
        assert_eq!(said(&panel, "access-allow-label", cx).as_deref(), Some("Pair"));
        let lasts = said(&panel, "approval-pair-lasts", cx).expect("how long");
        match role {
            Role::Browser => assert!(
                lasts.contains("If this is Firefox, the pairing ends when Firefox quits")
                    && lasts.contains("In any other browser it lasts until you revoke it"),
                "{label}: {lasts}"
            ),
            Role::Terminal => assert!(lasts.contains("lasts until you revoke it"), "{lasts}"),
        }
        assert!(!lasts.to_lowercase().contains(&label.to_lowercase()) || label == "firefox");
    }
    let [_, fill, workflow] = other_cards();
    for card in [fill, workflow, plain_run().pending.expect("run")] {
        let (panel, _, cx) = open(waiting(card), cx);
        assert_eq!(said(&panel, "access-allow-label", cx).as_deref(), Some("Allow once"));
        assert!(said(&panel, "approval-pair-lasts", cx).is_none());
    }
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// Every launch card says who works through the pairing and how the output is
/// protected, in one of four texts, and names a program that changed lately.
#[gpui::test]
fn a_run_card_says_whose_pairing_asks_and_how_output_is_protected(cx: &mut TestAppContext) {
    use oxidevault_access::protocol::{Masking, PairingUse};
    let (panel, _, cx) = open(plain_run(), cx);
    for (masking, output) in [
        (Masking::Off, "Output is not masked"),
        (Masking::Terminal, "Output goes to the terminal, not masked"),
        (Masking::Stdout, "Captured output is masked"),
        (Masking::Stderr, "Captured output is masked"),
        (Masking::Captured, "Captured output is masked"),
        (Masking::Full, "All output is masked"),
    ] {
        for (pairing_use, text) in [
            (Some(PairingUse::Person), "person"),
            (Some(PairingUse::Agent), "agent"),
            (None, "use not set"),
        ] {
            for (program_changed, changed) in [
                (None, None),
                (Some(5), Some("Program changed just now")),
                (Some(750), Some("Program changed 12 min ago")),
                (Some(7_300), Some("Program changed 2 h ago")),
            ] {
                let mut next = plain_run();
                let run = next.pending.as_mut().and_then(|card| card.run.as_mut()).expect("run");
                (run.masking, run.pairing_use, run.program_changed) = (masking, pairing_use, program_changed);
                panel.update(cx, |panel, cx| {
                    panel.state = next;
                    cx.notify();
                });
                draw(cx);
                let said = |name: &str| panel.read_with(cx, |panel, _| panel.text(name));
                assert_eq!(said("approval-output").as_deref(), Some(output));
                assert_eq!(said("approval-use").as_deref(), Some(text));
                if let Some(changed) = changed {
                    assert_eq!(said("approval-program-changed").as_deref(), Some(changed));
                }
            }
        }
    }
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// The pairing card names the use that **Pair** confirms.
#[gpui::test]
fn a_pairing_card_names_the_use_it_confirms(cx: &mut TestAppContext) {
    use oxidevault_access::protocol::PairingUse;
    let card = |pairing_use| {
        let [mut card, _, _] = other_cards();
        card.pairing = Some(oxidevault_access::protocol::Role::Terminal);
        card.pairing_use = Some(pairing_use);
        waiting(card)
    };
    let (panel, _, cx) = open(card(PairingUse::Agent), cx);
    let said = panel
        .read_with(cx, |panel, _| panel.text("approval-pair-use"))
        .expect("the use");
    assert!(said.starts_with("Paired for: agent."));
    panel.update(cx, |panel, cx| {
        panel.state = card(PairingUse::Person);
        cx.notify();
    });
    draw(cx);
    let said = panel
        .read_with(cx, |panel, _| panel.text("approval-pair-use"))
        .expect("the use");
    assert!(said.starts_with("Paired for: person."));
}

#[gpui::test]
fn exact_scan_controls_keep_pending_approvals_in_place_and_identify_the_visible_report(cx: &mut TestAppContext) {
    let (panel, log, cx) = open(plain_run(), cx);
    let allow = cx.debug_bounds("access-allow").expect("pending decision");
    let mut state = plain_run();
    state.scanning = true;
    panel.update(cx, |panel, cx| panel.set_state(state, cx));
    click("access-cancel-scan", cx);
    assert_eq!(cx.debug_bounds("access-allow"), Some(allow));
    assert!(!shown("copy-scan-report", cx));
    assert_eq!(*log.borrow(), ["cancel-scan"]);

    let completed = |generation| ViewState {
        scan: Some(crate::access::ScanDisplay {
            generation,
            text: "example.txt:2   sample".into(),
        }),
        ..plain_run()
    };
    panel.update(cx, |panel, cx| panel.set_state(completed(41), cx));
    assert!(!shown("access-cancel-scan", cx));
    assert_eq!(cx.debug_bounds("access-allow"), Some(allow));
    first_mouse_click("copy-scan-report", cx);
    assert_eq!(*log.borrow(), ["cancel-scan"]);
    click("copy-scan-report", cx);
    // A press begun on one report must not copy another report that replaced it.
    let point = cx.debug_bounds("copy-scan-report").expect("copy").center();
    cx.simulate_mouse_down(point, gpui::MouseButton::Left, gpui::Modifiers::none());
    panel.update(cx, |panel, cx| panel.set_state(completed(42), cx));
    draw(cx);
    cx.simulate_mouse_up(point, gpui::MouseButton::Left, gpui::Modifiers::none());
    click("access-dismiss-scan", cx);
    assert_eq!(*log.borrow(), ["cancel-scan", "copy-scan 41", "dismiss-scan 42"]);

    panel.update(cx, |panel, cx| panel.set_state(ViewState::default(), cx));
    assert!(said(&panel, "access-scan-report", cx).is_none());
    assert!(!shown("copy-scan-report", cx) && !shown("access-dismiss-scan", cx));
}

#[gpui::test]
fn worktree_card_shows_both_branches_and_guards_copy_separately(cx: &mut TestAppContext) {
    use crate::access::ProjectRequest;
    use crate::access::checkout::{Checkout, Head};
    use crate::access::worktree::{Mapping, Summary};
    let state = |guarded: bool| ViewState {
        enabled: true,
        add_guarded: if guarded { vec![6] } else { vec![] },
        project_requests: vec![ProjectRequest {
            id: 6,
            project: key("/synthetic/topic/web"),
            client: "Synthetic terminal".into(),
            remaining: Duration::from_secs(30),
            offer: Some(Summary {
                source: key("/synthetic/main/web"),
                from: Checkout {
                    worktree: None,
                    head: Head::Branch("main".into()),
                },
                to: Checkout {
                    worktree: Some("topic".into()),
                    head: Head::Branch("next".into()),
                },
                rows: vec![Mapping {
                    alias: "example".into(),
                    title: "Test entry".into(),
                    field: "Password".into(),
                }],
            }),
        }],
        ..Default::default()
    };
    let (panel, log, cx) = open(state(true), cx);
    draw(cx);
    assert!(cx.update(|window, cx| panel.read(cx).skip_copy.is_focused(window)));
    press_key("enter", cx);
    assert_eq!(log.borrow().as_slice(), ["decline 6"]);
    log.borrow_mut().clear();
    draw(cx);
    assert!(
        said(&panel, "worktree-source", cx)
            .unwrap()
            .contains("/synthetic/main/web")
    );
    assert!(said(&panel, "worktree-target", cx).unwrap().contains("branch next"));
    assert_eq!(
        said(&panel, "worktree-alias-0", cx).unwrap(),
        "example → “Test entry” · Password"
    );
    click("project-request-add-0", cx);
    assert!(log.borrow().is_empty());
    click("project-request-decline-0", cx);
    panel.update(cx, |panel, cx| panel.set_state(state(false), cx));
    click("project-request-add-0", cx);
    assert_eq!(&*log.borrow(), &["decline 6", "confirm 6"]);

    assert!(
        said(&panel, "worktree-warning", cx)
            .unwrap()
            .contains("approve a command")
    );
    log.borrow_mut().clear();
    cx.update(|window, cx| window.focus(&panel.read(cx).skip_copy.clone(), cx));
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(cx.update(|window, cx| panel.read(cx).confirm_copy.is_focused(window)));
    press_key("enter", cx);
    assert_eq!(log.borrow().as_slice(), ["confirm 6"]);
}
