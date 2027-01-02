// @see docs/specs/400-cli-and-terminal/spec.md [FR-7] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
use super::*;
use oxidevault_access::protocol::{
    ActivityOutcome, ActivityRow, ApprovalRow, ListedEnvironment, RequestKind, WaitingRequest,
};
use ratatui::{Terminal, backend::TestBackend};

fn sample() -> Model {
    let mut m = Model::new("build-agent", false);
    let project = "/work/storefront".to_owned();
    let answer = ResultBody::overview(
        VaultState::Unlocked,
        None,
        Some(WaitingRequest {
            kind: RequestKind::Launch,
            project: Some(project.clone()),
            environment: None,
            program: Some("make".into()),
            argv: Some(vec!["SYNTHETIC_SECRET_MARKER".into()]),
            seconds_left: 41,
        }),
        vec![ApprovalRow {
            project: project.clone(),
            environment: None,
            seconds_left: 71,
            uses_left: 3,
        }],
        vec![ListedEnvironment {
            project: project.clone(),
            environment: None,
            state: ProjectState::Active,
            aliases: vec![],
        }],
        vec![ActivityRow {
            kind: RequestKind::Launch,
            outcome: ActivityOutcome::Approved,
            project: Some(project),
            environment: None,
            time: 38520,
        }],
    );
    m.replace(Instant::now(), Ok(answer));
    m
}
fn screen(m: &mut Model) -> String {
    let mut t = Terminal::new(TestBackend::new(80, 24)).unwrap();
    t.draw(|f| m.draw(f)).unwrap();
    t.backend()
        .buffer()
        .content
        .chunks(80)
        .map(|row| {
            row.iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
#[test]
fn four_tabs() {
    let mut m = sample();
    for tab in ["overview", "projects", "approvals", "activity"] {
        let rendered = screen(&mut m);
        assert!(!rendered.contains("SYNTHETIC_SECRET_MARKER"));
        insta::assert_snapshot!(tab, rendered);
        assert_eq!(m.update(&Event::Key(KeyCode::Tab.into())), Action::Continue);
    }
}
// @see docs/specs/400-cli-and-terminal/spec.md [FR-7] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
#[test]
fn lost_or_stale_connections_clear_rows_and_paste_is_inert() {
    let mut m = sample();
    assert_eq!(m.update(&Event::Paste("q4".into())), Action::Continue);
    assert!(m.filter.is_empty());
    assert_eq!(m.tab, 0);
    m.expire(m.sampled + Duration::from_secs(2));
    assert!(!screen(&mut m).contains("storefront"));
    let mut m = sample();
    m.replace(Instant::now(), Err(Code::Locked));
    assert!(!screen(&mut m).contains("storefront"));
    m.update(&Event::Key(KeyCode::Char('/').into()));
    m.update(&Event::Paste("q\x1b[2J4".into()));
    assert_eq!(m.filter, "q4");
}

#[test]
fn onboarding_empty_filter_explains_escape_and_preserves_lock_messages() {
    let mut m = sample();
    for tab in 0..4 {
        m.tab = tab;
        m.update(&Event::Key(KeyCode::Char('/').into()));
        m.update(&Event::Paste("absent".into()));
        assert!(screen(&mut m).contains("No matching results"));
        m.update(&Event::Key(KeyCode::Enter.into()));
        assert!(screen(&mut m).contains("Press Esc to clear the filter"));
        m.update(&Event::Key(KeyCode::Esc.into()));
        assert!(screen(&mut m).contains("storefront"));
    }
    m.filter = "absent".into();
    m.replace(Instant::now(), Err(Code::Locked));
    let locked = screen(&mut m);
    assert!(locked.contains("Vault locked."));
    assert!(!locked.contains("No matching results"));
}
