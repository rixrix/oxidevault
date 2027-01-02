//! Git credentials through the real broker: who may ask, which host matches, what the card
//! shows, what is checked again at release and what history keeps.
//!
//! Every host, path, name and value here is synthetic.
// @see docs/specs/320-approvals/spec.md [FR-6]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
// @see docs/specs/420-git-helper/spec.md [FR-3] [FR-4]
// @see docs/specs/420-git-helper/design.md [DES-REPLY]

use super::*;

const HOST: &str = "git.example.com";
const PATH: &str = "synthetic-org/private-repository.git";
const USER: &str = "synthetic-git-user";
const VALUE: &str = "synthetic-git-value";
const TITLE: &str = "Synthetic Git login";

/// A desk whose first two entries hold usable logins, with a person's terminal on connection 1.
fn ready(cx: &mut TestAppContext) -> (Desk, String) {
    let mut desk = desk(cx);
    desk.edit(1, |edit| edit.password = "synthetic-second".to_owned().into(), cx);
    desk.edit(
        0,
        |edit| {
            edit.title = TITLE.into();
            edit.username = USER.into();
            edit.password = VALUE.to_owned().into();
        },
        cx,
    );
    let pair = desk.client(1, Role::Terminal, "Terminal A");
    desk.access
        .storage()
        .expect("store")
        .set_pairing_use(&pair, PairingUse::Person)
        .expect("person");
    (desk, pair)
}

fn add(desk: &mut Desk, host: &str, entry: usize, field: &str, cx: &mut TestAppContext) -> Result<(), String> {
    let id = desk.entries[entry];
    let access = &mut desk.access;
    desk.session
        .read_with(cx, |s, _| access.bind_git_host(s, host, id, field))
}

fn hosts(desk: &Desk, cx: &mut TestAppContext) -> Vec<GitHostRow> {
    desk.session.read_with(cx, |s, _| desk.access.git_hosts(s))
}

fn ask(desk: &mut Desk, connection: u64, host: &str, path: Option<&str>, cx: &mut TestAppContext) -> Sent {
    let op = Operation::GitCredential {
        host: host.into(),
        path: path.map(str::to_owned),
    };
    desk.send(connection, op, cx)
}

/// Ask, then allow the card once.
fn allow(desk: &mut Desk, host: &str, cx: &mut TestAppContext) -> (Sent, Result<(), String>) {
    let sent = ask(desk, 1, host, None, cx);
    assert!(matches!(sent.result, Ok(None)), "{host}: the request asks");
    let now = Instant::now();
    let card = desk.access.pending(now).expect("card");
    let answered = desk.decide(card.id, true, now, cx);
    (sent, answered)
}

fn refused(sent: &Sent) -> Option<Code> {
    match sent.reply() {
        Answer::Failure(code) => Some(code),
        Answer::Success(_) => None,
    }
}

fn outcomes(desk: &Desk) -> Vec<HistoryOutcome> {
    desk.access
        .history_rows()
        .iter()
        .filter(|row| row.operation == HistoryOperation::GitCredential)
        .map(|row| row.outcome)
        .collect()
}

#[gpui::test]
fn a_host_is_stored_in_lower_case_once_and_a_port_is_part_of_it(cx: &mut TestAppContext) {
    let (mut desk, _) = ready(cx);
    add(&mut desk, "Git.Example.COM", 0, "Password", cx).expect("add");
    // The same host in any case is a duplicate, whichever entry it names.
    for again in [HOST, "GIT.example.com"] {
        let error = add(&mut desk, again, 1, "Password", cx).expect_err("duplicate");
        assert!(error.contains("already"), "{error}");
    }
    // A named port is another host, the default HTTPS port included.
    add(&mut desk, "git.example.com:443", 0, "Password", cx).expect("explicit port");
    add(&mut desk, "git.example.com:8443", 0, "Password", cx).expect("other port");
    let rows = hosts(&desk, cx);
    let names: Vec<_> = rows.iter().map(|row| row.host.as_str()).collect();
    assert_eq!(names, [HOST, "git.example.com:443", "git.example.com:8443"]);
    assert!(rows.iter().all(|row| row.state == AliasState::Ready));
    assert_eq!(rows[0].title.as_deref(), Some(TITLE));
}

#[gpui::test]
fn only_a_plain_host_and_a_field_that_can_be_a_password_are_accepted(cx: &mut TestAppContext) {
    let (mut desk, _) = ready(cx);
    for bad in [
        "",
        " ",
        "https://git.example.com",
        "git.example.com/",
        "user@git.example.com",
        "*.example.com",
        "git.example.com:",
        "git.example.com:0",
        "git.example.com:0443",
        "git.example.com:65536",
        "git.example.com\n",
    ] {
        assert!(add(&mut desk, bad, 0, "Password", cx).is_err(), "{bad:?}");
    }
    for field in ["UserName", "URL", "synthetic-absent"] {
        assert!(add(&mut desk, HOST, 0, field, cx).is_err(), "{field}");
    }
    // A value Git's line format cannot carry is refused while the person can still act on it.
    for value in ["", "synthetic\nline", "synthetic\rreturn"] {
        desk.edit(0, |edit| edit.password = value.to_owned().into(), cx);
        let error = add(&mut desk, HOST, 0, "Password", cx).expect_err("unusable value");
        assert!(!error.contains("synthetic"), "{error}");
    }
    assert!(hosts(&desk, cx).is_empty());
    assert!(!desk.journal().contains("git_hosts"));
}

// @see docs/specs/320-approvals/spec.md [FR-6]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
#[gpui::test]
fn an_allowed_request_gives_the_login_once_and_the_next_one_asks_again(cx: &mut TestAppContext) {
    let (mut desk, _) = ready(cx);
    add(&mut desk, HOST, 0, "Password", cx).expect("add");
    for round in 0..2 {
        let sent = ask(&mut desk, 1, "GIT.example.com", Some(PATH), cx);
        assert!(matches!(sent.result, Ok(None)), "round {round}: every request asks");
        assert!(sent.replies.try_recv().is_err(), "nothing leaves before the answer");
        let now = Instant::now();
        let card = desk.access.pending(now).expect("card");
        assert_eq!(card.heading, "Give a Git credential once?");
        assert!(card.run.is_none() && card.choices.is_empty() && card.project.is_none());
        let git = card.git.expect("git card");
        // The host as the requester wrote it, not as it is stored.
        assert_eq!(git.host, "GIT.example.com");
        assert_eq!(git.path.as_deref(), Some(PATH));
        assert_eq!((git.entry.as_str(), git.field.as_str()), (TITLE, "Password"));
        assert!(git.recipient.starts_with("Terminal A"));
        // No timed form, and trying it leaves the request waiting.
        let access = &mut desk.access;
        let timed = desk
            .session
            .read_with(cx, |s, _| access.approve_for(card.id, 900, false, s, now));
        assert!(timed.is_err());
        desk.decide(card.id, true, now, cx).expect("allow once");
        let Answer::Success(ResultBody::Credential { username, password }) = sent.reply() else {
            panic!("round {round}: no credential");
        };
        assert_eq!(username.expect("user name").expose(), USER);
        assert!(password.expose() == VALUE);
        assert!(desk.access.grants().is_empty());
        assert_eq!(outcomes(&desk).len(), round + 1);
        assert_eq!(outcomes(&desk)[0], HistoryOutcome::Approved);
    }
}

#[gpui::test]
fn a_grant_attached_to_a_git_credential_releases_nothing(cx: &mut TestAppContext) {
    let (mut desk, _) = ready(cx);
    add(&mut desk, HOST, 0, "Password", cx).expect("add");
    let sent = ask(&mut desk, 1, HOST, None, cx);
    let now = Instant::now();
    let card = desk.access.pending(now).expect("card");
    // Past the check in `approve_for`, the release refuses it on its own.
    let access = &mut desk.access;
    let answered = desk
        .session
        .read_with(cx, |s, _| access.answer(card.id, true, Some((900, true)), s, now));
    assert!(answered.is_err());
    assert_eq!(refused(&sent), Some(Code::Denied));
    assert!(desk.access.grants().is_empty() && desk.access.held_value_digests().is_empty());
}

#[gpui::test]
fn an_entry_without_a_user_name_gives_the_password_alone_and_no_path_is_invented(cx: &mut TestAppContext) {
    let (mut desk, _) = ready(cx);
    add(&mut desk, HOST, 0, "Password", cx).expect("add");
    desk.edit(0, |edit| edit.username = String::new(), cx);
    let sent = ask(&mut desk, 1, HOST, None, cx);
    let now = Instant::now();
    let card = desk.access.pending(now).expect("card");
    assert!(card.git.as_ref().expect("git card").path.is_none());
    desk.decide(card.id, true, now, cx).expect("allow");
    assert!(matches!(
        sent.reply(),
        Answer::Success(ResultBody::Credential { username: None, .. })
    ));
}

/// Refused before a card: no intent, no notification and not one byte written.
#[gpui::test]
fn unbound_malformed_and_agent_requests_reach_no_card_and_write_nothing(cx: &mut TestAppContext) {
    let (mut desk, person) = ready(cx);
    add(&mut desk, HOST, 0, "Password", cx).expect("add");
    let agent = desk.client(2, Role::Terminal, "Terminal B");
    desk.client(3, Role::Browser, "Browser");
    desk.access
        .set_client_use(&agent, PairingUse::Agent, Instant::now())
        .expect("agent");
    desk.attach(1, &person, Role::Terminal);
    desk.attach(2, &agent, Role::Terminal);
    desk.client(4, Role::Terminal, "Unclassified");
    let journal = desk.journal();
    let long = "a".repeat(protocol::MAX_GIT_PATH + 1);
    let cases: [(u64, &str, Option<&str>, Code); 15] = [
        (4, HOST, None, Code::WrongCapability),
        (1, "git.example.com:08443", None, Code::InvalidRequest),
        (1, "other.example.com", None, Code::MissingBinding),
        (1, "sub.git.example.com", None, Code::MissingBinding),
        (1, "git.example.com:443", None, Code::MissingBinding),
        (1, "git.example.com:8443", None, Code::MissingBinding),
        (1, "", None, Code::InvalidRequest),
        (1, "git.example.com\n", None, Code::InvalidRequest),
        (1, "git.example.com\0", None, Code::InvalidRequest),
        (1, HOST, Some("a\nb"), Code::InvalidRequest),
        (1, HOST, Some("a\rb"), Code::InvalidRequest),
        (1, HOST, Some("a\u{202e}b"), Code::InvalidRequest),
        (1, HOST, Some(&long), Code::InvalidRequest),
        (2, HOST, None, Code::WrongCapability),
        (3, HOST, None, Code::WrongCapability),
    ];
    for (connection, host, path, code) in cases {
        let sent = ask(&mut desk, connection, host, path, cx);
        assert_eq!(sent.code(), Some(code), "{connection} {host:?}");
        assert!(
            desk.access.pending(Instant::now()).is_none(),
            "{host:?}: a card appeared"
        );
        assert!(desk.journal() == journal, "{host:?}: the journal changed");
    }
    // An agent learns nothing from the answer about which hosts are bound.
    let unknown = ask(&mut desk, 2, "other.example.com", None, cx);
    assert_eq!(unknown.code(), Some(Code::WrongCapability));
}

#[gpui::test]
fn a_binding_with_a_port_answers_only_that_port(cx: &mut TestAppContext) {
    let (mut desk, _) = ready(cx);
    add(&mut desk, "git.example.com:8443", 0, "Password", cx).expect("add");
    for other in [HOST, "git.example.com:443"] {
        assert_eq!(
            ask(&mut desk, 1, other, None, cx).code(),
            Some(Code::MissingBinding),
            "{other}"
        );
    }
    let (sent, answered) = allow(&mut desk, "git.example.com:8443", cx);
    answered.expect("allow");
    assert_eq!(refused(&sent), None);
}

/// What the card named is checked again when the person allows it.
#[gpui::test]
fn a_change_between_the_card_and_the_answer_releases_nothing(cx: &mut TestAppContext) {
    for change in [
        "removed",
        "replaced",
        "edited",
        "revoked",
        "agent",
        "paused",
        "disconnected",
    ] {
        let (mut desk, pair) = ready(cx);
        add(&mut desk, HOST, 0, "Password", cx).expect("add");
        let sent = ask(&mut desk, 1, HOST, Some(PATH), cx);
        let now = Instant::now();
        let card = desk.access.pending(now).expect("card");
        let id = hosts(&desk, cx)[0].id.clone();
        match change {
            "removed" => desk.access.remove_git_host(&id, now).expect("remove"),
            // Straight in the store, so only the check at release can notice.
            "replaced" => {
                let store = desk.access.storage().expect("store");
                store.remove_git_host(&id).expect("remove");
                add(&mut desk, HOST, 1, "Password", cx).expect("add again");
            }
            "edited" => desk.edit(0, |edit| edit.password = "synthetic-other".to_owned().into(), cx),
            "revoked" => desk.access.revoke_client(&pair).expect("revoke"),
            "agent" => {
                let store = desk.access.storage().expect("store");
                store.set_pairing_use(&pair, PairingUse::Agent).expect("agent");
            }
            "paused" => desk.access.pause_all(),
            _ => desk.access.closed(1),
        }
        assert!(desk.decide(card.id, true, now, cx).is_err(), "{change}");
        while let Ok((_, reply)) = sent.replies.try_recv() {
            assert!(!matches!(reply.into_outcome(), Answer::Success(_)), "{change}");
        }
        assert!(
            outcomes(&desk)
                .iter()
                .all(|outcome| matches!(outcome, HistoryOutcome::Cancelled | HistoryOutcome::Failed)),
            "{change}: {:?}",
            outcomes(&desk)
        );
    }
}

#[gpui::test]
fn an_entry_that_became_unavailable_is_refused_before_a_card_and_shown_on_the_screen(cx: &mut TestAppContext) {
    let (mut desk, _) = ready(cx);
    add(&mut desk, HOST, 0, "Password", cx).expect("add");
    desk.edit(0, |edit| edit.expires = Some(1), cx);
    assert_eq!(ask(&mut desk, 1, HOST, None, cx).code(), Some(Code::MissingBinding));
    let rows = hosts(&desk, cx);
    assert_eq!(rows[0].state, AliasState::EntryExpired);
    assert!(rows[0].title.is_none());
}

/// Git reads one `key=value` line for each field, so a value with a line break could add a
/// field of its own. Nothing is sent, and no message or record holds the value.
#[gpui::test]
fn a_value_that_git_cannot_carry_fails_closed_at_release(cx: &mut TestAppContext) {
    for (user, value) in [
        (USER, "synthetic-raw\nhost=evil.example.com"),
        (USER, "synthetic-raw\rreturn"),
        (USER, "synthetic-raw\ttab"),
        (USER, ""),
        ("synthetic-raw\nuser", VALUE),
    ] {
        let (mut desk, _) = ready(cx);
        add(&mut desk, HOST, 0, "Password", cx).expect("add");
        desk.edit(
            0,
            |edit| {
                edit.username = user.into();
                edit.password = value.to_owned().into();
            },
            cx,
        );
        let (sent, answered) = allow(&mut desk, HOST, cx);
        let error = answered.expect_err("refused");
        assert!(error.contains("Nothing was released"), "{error}");
        assert!(!error.contains("synthetic"), "{error}");
        assert_eq!(refused(&sent), Some(Code::Unavailable));
        assert_eq!(outcomes(&desk), [HistoryOutcome::Failed]);
        assert!(!desk.journal().contains("synthetic-raw"));
    }
}

/// The outcome is recorded before the value leaves, so a history that cannot be written
/// releases nothing.
#[gpui::test]
fn a_history_that_cannot_be_written_releases_nothing(cx: &mut TestAppContext) {
    let (mut desk, _) = ready(cx);
    add(&mut desk, HOST, 0, "Password", cx).expect("add");
    let sent = ask(&mut desk, 1, HOST, None, cx);
    let now = Instant::now();
    let card = desk.access.pending(now).expect("card");
    let store = desk.access.storage().expect("store");
    // The write that opens the release succeeds and the one that records its outcome fails.
    store.interrupt = Some(store::WriteStage::Appended);
    store.interrupt_after = 1;
    assert!(desk.decide(card.id, true, now, cx).is_err());
    while let Ok((_, reply)) = sent.replies.try_recv() {
        assert!(!matches!(reply.into_outcome(), Answer::Success(_)));
    }
}

#[gpui::test]
fn a_locked_or_suspended_vault_refuses_before_the_host_is_looked_up(cx: &mut TestAppContext) {
    let (mut desk, pair) = ready(cx);
    add(&mut desk, HOST, 0, "Password", cx).expect("add");
    let op = |host: &str| Operation::GitCredential {
        host: host.into(),
        path: None,
    };
    for host in [HOST, "other.example.com"] {
        let (route, _peer, _replies) = Route::for_test(1, "r1");
        let locked = desk.access.request(None, &Arc::new(route), op(host), Instant::now());
        assert_eq!(locked.err(), Some(Refusal::Code(Code::Locked)), "{host}");
    }
    desk.access.pause_all();
    desk.attach(1, &pair, Role::Terminal);
    for host in [HOST, "other.example.com"] {
        assert_eq!(desk.send(1, op(host), cx).code(), Some(Code::Suspended), "{host}");
    }
}

#[gpui::test]
fn git_requests_are_counted_and_pause_a_client_after_three_denials(cx: &mut TestAppContext) {
    let (mut desk, _) = ready(cx);
    add(&mut desk, HOST, 0, "Password", cx).expect("add");
    desk.access.limiter = limiter::Limiter::default();
    for _ in 0..3 {
        let sent = ask(&mut desk, 1, HOST, None, cx);
        assert!(matches!(sent.result, Ok(None)));
        // One pair holds one prompt.
        assert_eq!(ask(&mut desk, 1, HOST, None, cx).code(), Some(Code::Busy));
        let now = Instant::now();
        let card = desk.access.pending(now).expect("card");
        desk.decide(card.id, false, now, cx).expect("deny");
        assert_eq!(refused(&sent), Some(Code::Denied));
    }
    assert_eq!(ask(&mut desk, 1, HOST, None, cx).code(), Some(Code::CoolingDown));
    assert!(desk.access.pending(Instant::now()).is_none());
}

#[gpui::test]
fn the_overview_names_a_waiting_and_a_past_git_request_without_host_or_path(cx: &mut TestAppContext) {
    let (mut desk, _) = ready(cx);
    add(&mut desk, HOST, 0, "Password", cx).expect("add");
    allow(&mut desk, HOST, cx).1.expect("allow");
    let _waiting = ask(&mut desk, 1, HOST, Some(PATH), cx);
    let reply = desk.send(1, Operation::ClientOverview {}, cx);
    let Ok(Some(ResultBody::Overview {
        waiting: Some(waiting),
        recent,
        ..
    })) = reply.result
    else {
        panic!("expected an overview with a waiting row");
    };
    assert_eq!(waiting.kind, protocol::RequestKind::GitCredential);
    assert!(waiting.project.is_none() && waiting.environment.is_none() && waiting.program.is_none());
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].kind, protocol::RequestKind::GitCredential);
    assert!(recent[0].project.is_none());
}

/// The journal names a host only in its binding. No record holds a path, a title or a value,
/// and all of it reads the same after the store is opened again.
#[gpui::test]
fn history_is_redacted_and_survives_a_reopen_and_a_removal(cx: &mut TestAppContext) {
    let (mut desk, pair) = ready(cx);
    add(&mut desk, HOST, 0, "Password", cx).expect("add");
    let sent = ask(&mut desk, 1, HOST, Some(PATH), cx);
    let now = Instant::now();
    let card = desk.access.pending(now).expect("card");
    desk.decide(card.id, true, now, cx).expect("allow");
    assert_eq!(refused(&sent), None);
    let reopen = |desk: &mut Desk, cx: &mut TestAppContext| {
        desk.access.disable().expect("disable");
        let access = &mut desk.access;
        desk.session.read_with(cx, |s, _| access.enable(s)).expect("enable");
    };
    reopen(&mut desk, cx);
    let rows = hosts(&desk, cx);
    assert_eq!((rows.len(), rows[0].host.as_str()), (1, HOST));
    let row = |desk: &Desk, operation: HistoryOperation| {
        desk.access
            .history_rows()
            .into_iter()
            .find(|row| row.operation == operation)
            .expect("history row")
    };
    let request = row(&desk, HistoryOperation::GitCredential);
    assert_eq!(request.scope, HOST);
    assert_eq!(request.outcome, HistoryOutcome::Approved);
    assert_eq!(request.client.as_deref(), Some(pair.as_str()));
    let added = row(&desk, HistoryOperation::GitHostAdded);
    assert_eq!((added.caller.as_str(), added.scope.as_str()), ("Desktop", HOST));
    assert!(added.client.is_none() && added.outcome == HistoryOutcome::Done);
    desk.access.remove_git_host(&rows[0].id, now).expect("remove");
    assert!(desk.access.remove_git_host(&rows[0].id, now).is_err());
    reopen(&mut desk, cx);
    assert!(hosts(&desk, cx).is_empty());
    for operation in [
        HistoryOperation::GitCredential,
        HistoryOperation::GitHostAdded,
        HistoryOperation::GitHostRemoved,
    ] {
        assert_eq!(row(&desk, operation).scope, "Removed Git host");
    }
    let journal = desk.journal();
    for secret in [PATH, TITLE, USER, VALUE] {
        assert!(
            !journal.contains(secret),
            "the journal holds a path, a title or a value"
        );
    }
    // With the binding gone, the last state names the host nowhere.
    assert!(!journal.lines().last().expect("state").contains(HOST));
}
