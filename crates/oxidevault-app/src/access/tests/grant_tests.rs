//! Broker tests for approvals for a limited time, client labels and project listing.
//! Values are compared by digest and never printed.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-18] [DES-GRANT]

use std::sync::atomic::{AtomicU64, Ordering};

use sha2::Digest as _;

use super::*;

const ARGUMENT: &str = "synthetic-argument-71";

fn digest(text: &str) -> [u8; 32] {
    sha2::Sha256::digest(text.as_bytes()).into()
}

struct Bench {
    desk: Desk,
    pair: String,
    /// A private copy of a system program, so a test can replace it.
    tool: PathBuf,
    clock: Arc<AtomicU64>,
}

impl Bench {
    /// A ready desk with pair A on connections 1 and 2 and a clock the test moves.
    fn new(cx: &mut TestAppContext) -> Self {
        let (mut desk, pair) = Desk::ready(cx);
        let tool = desk.temp.path().canonicalize().expect("temp").join("tool");
        fs::copy("/bin/echo", &tool).expect("private program");
        let clock = Arc::new(AtomicU64::new(1_000));
        desk.access.set_grant_clock(clock.clone());
        Self {
            desk,
            pair,
            tool,
            clock,
        }
    }

    fn op(&self, argv: &[&str]) -> Operation {
        run_op(&self.desk.project, None, &self.tool, argv)
    }

    fn run(&mut self, connection: u64, argv: &[&str], cx: &mut TestAppContext) -> Sent {
        self.settle(connection, cx);
        let op = self.op(argv);
        self.desk.send(connection, op, cx)
    }

    /// Acknowledge the last release on this connection, as the CLI does before it starts
    /// the program. A connection with an unacknowledged release is answered `busy`.
    fn settle(&mut self, connection: u64, cx: &mut TestAppContext) {
        let open = self
            .desk
            .access
            .receipts
            .iter()
            .any(|((c, _), delivery)| *c == connection && !delivery.acked);
        if open {
            let _ = self
                .desk
                .send(connection, Operation::LaunchAck { request: "r1".into() }, cx);
        }
    }

    /// Send with no vault session, as the broker is driven while the vault is locked.
    fn locked(&mut self, connection: u64, op: Operation) -> Sent {
        let (route, peer, replies) = Route::for_test(connection, "r1");
        let result = self.desk.access.request(None, &Arc::new(route), op, Instant::now());
        Sent {
            result,
            _peer: peer,
            replies,
        }
    }

    /// Answer the visible card with **Allow for…**, after the guard time.
    fn approve(&mut self, secs: u32, keep: bool, cx: &mut TestAppContext) -> Result<(), String> {
        let now = Instant::now();
        let id = self.desk.access.pending(now).expect("a card").id;
        let access = &mut self.desk.access;
        self.desk
            .session
            .read_with(cx, |s, _| access.approve_for(id, secs, keep, s, now + ui::ALLOW_GUARD))
    }

    /// Ask on connection 1, approve for a time and return the first answer.
    fn grant(&mut self, argv: &[&str], secs: u32, keep: bool, cx: &mut TestAppContext) -> Release {
        let sent = self.run(1, argv, cx);
        assert!(matches!(sent.result, Ok(None)), "the first request asks");
        self.approve(secs, keep, cx).expect("allow for a time");
        match sent.reply() {
            Answer::Success(ResultBody::Released { release, .. }) => release,
            _ => panic!("the approved request was not released"),
        }
    }

    /// Whether the request reached a card. The card is denied, which frees the pair's slot.
    fn prompts(&mut self, sent: &Sent, cx: &mut TestAppContext) -> bool {
        let now = Instant::now();
        let Some(card) = self.desk.access.pending(now) else {
            return false;
        };
        let asked = matches!(sent.result, Ok(None)) && card.run.is_some();
        self.desk.decide(card.id, false, now, cx).expect("deny");
        asked
    }

    fn attach(&mut self) {
        let pair = self.pair.clone();
        self.desk.attach(1, &pair, Role::Terminal);
        self.desk.attach(2, &pair, Role::Terminal);
    }

    fn advance(&self, seconds: u64) {
        self.clock.fetch_add(seconds * 1_000, Ordering::AcqRel);
    }

    /// Grant records in the journal's last committed state, oldest first.
    fn records(&self) -> Vec<serde_json::Value> {
        let journal = self.desk.journal();
        let state: serde_json::Value =
            serde_json::from_str(journal.lines().last().expect("a committed state")).expect("state");
        state["events"]
            .as_array()
            .expect("events")
            .iter()
            .filter(|event| !event["grant"].is_null())
            .map(|event| event["grant"].clone())
            .collect()
    }

    fn ended(&self) -> Vec<String> {
        self.records()
            .iter()
            .filter(|record| record["kind"] == "grant_ended")
            .map(|record| record["reason"].as_str().expect("reason").to_owned())
            .collect()
    }

    fn uses(&self) -> Vec<u64> {
        self.records()
            .iter()
            .filter(|record| record["kind"] == "grant_used")
            .map(|record| record["use"].as_u64().expect("use"))
            .collect()
    }

    fn value(&self, entry: usize, cx: &mut TestAppContext) -> [u8; 32] {
        let id = self.desk.entries[entry];
        self.desk.session.read_with(cx, |s, _| {
            let service = s.access_service().expect("unlocked");
            digest(
                service
                    .read_access_field(id, "Password", clock())
                    .expect("field")
                    .as_str(),
            )
        })
    }

    fn enable(&mut self, cx: &mut TestAppContext) {
        let access = &mut self.desk.access;
        self.desk
            .session
            .read_with(cx, |s, _| access.enable(s))
            .expect("enable");
    }
}

fn run_op(project: &Path, environment: Option<&str>, program: &Path, argv: &[&str]) -> Operation {
    Operation::Launch {
        project: project.to_str().expect("test path").into(),
        environment: environment.map(str::to_owned),
        executable: program.to_str().expect("test path").into(),
        argv: argv.iter().map(|a| (*a).to_owned()).collect(),
    }
}

/// The release of a request that was answered at once, with no card.
fn covered(sent: &Sent) -> Option<Release> {
    match &sent.result {
        Ok(Some(ResultBody::Released { release, .. })) => Some(*release),
        _ => None,
    }
}

fn sample(sent: &Sent) -> [u8; 32] {
    match &sent.result {
        Ok(Some(ResultBody::Released { env, .. })) => digest(env["SAMPLE"].expose()),
        _ => panic!("not a release"),
    }
}

fn granted(release: Option<Release>) -> u32 {
    match release {
        Some(Release::Granted { used, .. }) => used,
        _ => panic!("not released under a grant"),
    }
}

#[gpui::test]
fn only_the_desktop_action_creates_a_grant_and_the_same_plan_then_needs_no_prompt(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    // Allow once creates nothing.
    let once = bench.run(1, &[ARGUMENT], cx);
    let now = Instant::now();
    let id = bench.desk.access.pending(now).expect("card").id;
    bench.desk.decide(id, true, now, cx).expect("allow once");
    assert!(matches!(
        once.reply(),
        Answer::Success(ResultBody::Released {
            release: Release::Approved,
            ..
        })
    ));
    assert!(bench.desk.access.grants().is_empty() && bench.records().is_empty());
    // No request creates one: every operation a client can send leaves none behind.
    let project = bench.desk.project.to_str().expect("test path").to_owned();
    for op in [
        Operation::CheckBindings {
            project: project.clone(),
            environment: None,
        },
        Operation::ListProjects {},
        Operation::LaunchAck { request: "r1".into() },
        Operation::LaunchFailed { request: "r1".into() },
    ] {
        let _ = bench.desk.send(2, op, cx);
    }
    let again = bench.run(2, &[ARGUMENT], cx);
    assert!(bench.prompts(&again, cx), "an approval for one use covers one use");
    assert!(bench.desk.access.grants().is_empty());

    // Allow for a time: the approved release is use 1, and the same plan is then covered.
    let first = bench.grant(&[ARGUMENT], 900, false, cx);
    assert_eq!(
        first,
        Release::Granted {
            expires_at: bench.desk.access.grants()[0].expires_at,
            used: 1,
            use_limit: 100
        }
    );
    let intents = bench.desk.intents(HistoryOperation::Run);
    let second = bench.run(2, &[ARGUMENT], cx);
    assert_eq!(granted(covered(&second)), 2);
    assert!(bench.desk.access.pending(Instant::now()).is_none(), "no card");
    assert_eq!(sample(&second), bench.value(0, cx));
    // Each use journals its own intent and a record that names the grant.
    assert_eq!(bench.desk.intents(HistoryOperation::Run), intents + 1);
    assert_eq!(bench.uses(), [1, 2]);
    let records = bench.records();
    assert_eq!(records[0]["kind"], "grant_created");
    assert_eq!(records[0]["grant"], "grant-1");
    assert_eq!(records[0]["after_lock"], false);
    assert_eq!(records[0]["lifetime_secs"], 900);
    assert!(records.iter().all(|record| record["grant"] == "grant-1"));
    // The receipt of a use is recorded like any release.
    let ack = bench.desk.send(2, Operation::LaunchAck { request: "r1".into() }, cx);
    assert!(matches!(ack.result, Ok(Some(ResultBody::Authenticated))));
    let rows = bench.desk.access.history_rows();
    let run = rows
        .iter()
        .find(|row| row.operation == HistoryOperation::Run)
        .expect("the use");
    assert_eq!(run.outcome, HistoryOutcome::Delivered);
    let row = &bench.desk.access.grants()[0];
    assert_eq!((row.used, row.use_limit, row.held), (2, 100, false));
    assert_eq!(row.keys, ["SAMPLE"]);
    assert_eq!(row.arguments, [ARGUMENT]);
}

#[gpui::test]
fn a_request_matches_a_grant_only_when_every_part_of_the_plan_is_equal(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    // A second project and a named environment with the same template bytes and binding.
    let other = bench.desk.temp.path().canonicalize().expect("temp").join("other");
    fs::create_dir(&other).expect("second project");
    fs::write(other.join(".env.oxidevault"), "SAMPLE={{sample}}\n").expect("template");
    bench.desk.template(Some("staging"), "SAMPLE={{sample}}\n");
    bench.desk.bind(Some("staging"), "sample", 0, "Password", cx);
    let entry = bench.desk.entries[0];
    {
        let access = &mut bench.desk.access;
        let key = ProjectKey {
            path: other.clone(),
            environment: None,
        };
        bench.desk.session.read_with(cx, |s, _| {
            access.add_project(s, &other, None).expect("add");
            let picker = BindingProject::open(&key).expect("picker");
            access
                .bind(s, &picker, "sample", entry, "Password", BindingPurpose::Run)
                .expect("bind");
        });
    }
    bench.attach();
    bench.desk.client(3, Role::Terminal, "Terminal B");
    let plan = ["one", "two"];
    assert_eq!(granted(Some(bench.grant(&plan, 900, false, cx))), 1);
    let project = bench.desk.project.clone();
    let tool = bench.tool.clone();

    // Each row changes one part. The grant stays, and the changed request asks.
    let changed: [(&str, u64, Operation); 8] = [
        ("pair", 3, run_op(&project, None, &tool, &plan)),
        ("project folder", 2, run_op(&other, None, &tool, &plan)),
        ("environment", 2, run_op(&project, Some("staging"), &tool, &plan)),
        ("program", 2, run_op(&project, None, Path::new("/bin/cat"), &plan)),
        ("argument value", 2, run_op(&project, None, &tool, &["one", "other"])),
        ("argument order", 2, run_op(&project, None, &tool, &["two", "one"])),
        (
            "argument added",
            2,
            run_op(&project, None, &tool, &["one", "two", "three"]),
        ),
        ("argument removed", 2, run_op(&project, None, &tool, &["one"])),
    ];
    for (part, connection, op) in changed {
        let sent = bench.desk.send(connection, op, cx);
        assert!(bench.prompts(&sent, cx), "a changed {part} asks again");
        assert_eq!(bench.desk.access.grants().len(), 1, "{part}");
    }
    let same = bench.run(2, &plan, cx);
    assert_eq!(granted(covered(&same)), 2, "the approved plan is still covered");

    // The same request against a changed template, program file or binding asks, and
    // the grant that covered the old plan is over.
    type Change = fn(&mut Bench, &mut TestAppContext);
    let stale: [(&str, &str, Change); 3] = [
        ("template digest", "template_changed", |bench, _| {
            bench.desk.template(None, "SAMPLE={{sample}}\nEXTRA=1\n");
        }),
        ("program identity", "program_changed", |bench, _| {
            fs::remove_file(&bench.tool).expect("remove");
            fs::copy("/bin/cat", &bench.tool).expect("replace the program");
        }),
        ("binding set", "binding_changed", |bench, cx| {
            bench.desk.bind(None, "sample", 1, "Password", cx);
            bench.attach();
        }),
    ];
    for (part, reason, change) in stale {
        if bench.desk.access.grants().is_empty() {
            bench.grant(&plan, 900, false, cx);
        }
        change(&mut bench, cx);
        let sent = bench.run(2, &plan, cx);
        assert!(bench.prompts(&sent, cx), "a changed {part} asks again");
        assert!(bench.desk.access.grants().is_empty(), "{part}");
        assert_eq!(bench.ended().last().map(String::as_str), Some(reason));
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Ending {
    Lifetime,
    UseCount,
    Stopped,
    Locked,
    IdleSuspended,
    ProjectPaused,
    AllPaused,
    TurnedOff,
    VaultSwitched,
    Quit,
    Logout,
    PairRevoked,
    ProjectRemoved,
    Unbound,
    Rebound,
    TemplateChanged,
    ProgramChanged,
}

impl Ending {
    fn reason(self) -> GrantEndReason {
        match self {
            Self::Lifetime => GrantEndReason::Lifetime,
            Self::UseCount => GrantEndReason::UseCount,
            Self::Stopped => GrantEndReason::Stopped,
            Self::Locked => GrantEndReason::Locked,
            Self::IdleSuspended => GrantEndReason::IdleSuspended,
            Self::ProjectPaused | Self::AllPaused => GrantEndReason::Paused,
            Self::TurnedOff => GrantEndReason::TurnedOff,
            Self::VaultSwitched => GrantEndReason::VaultSwitched,
            Self::Quit => GrantEndReason::Quit,
            Self::Logout => GrantEndReason::Logout,
            Self::PairRevoked => GrantEndReason::PairRevoked,
            Self::ProjectRemoved => GrantEndReason::ProjectRemoved,
            Self::Unbound | Self::Rebound => GrantEndReason::BindingChanged,
            Self::TemplateChanged => GrantEndReason::TemplateChanged,
            Self::ProgramChanged => GrantEndReason::ProgramChanged,
        }
    }
}

/// Create a grant, cause one event, and check that the grant and its holder are gone,
/// that the end is recorded with its reason, and that the same request asks again.
/// A grant marked to keep working outlasts a lock and idle suspension, and nothing else.
fn ends(event: Ending, keep: bool, cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let held = bench.value(0, cx);
    bench.grant(&[ARGUMENT], 900, keep, cx);
    let before = bench.run(2, &[ARGUMENT], cx);
    assert_eq!(granted(covered(&before)), 2, "{event:?}");
    assert_eq!(
        bench.desk.access.held_value_digests(),
        if keep { vec![held] } else { vec![] }
    );
    let id = bench.desk.access.grants()[0].id;
    let key = bench.desk.key(None);
    let mut pair = bench.pair.clone();
    match event {
        Ending::Lifetime => bench.advance(900),
        Ending::UseCount => {
            let grant = bench.desk.access.grants.get_mut(id).expect("grant");
            grant.used = grant.limit - 1;
            let last = bench.run(2, &[ARGUMENT], cx);
            assert_eq!(granted(covered(&last)), 100, "the last use is served");
        }
        Ending::Stopped => bench.desk.access.stop_grant(id).expect("stop"),
        Ending::Locked => bench.desk.access.vault_left(false).expect("lock"),
        Ending::IdleSuspended => bench.desk.access.suspend_idle(),
        Ending::ProjectPaused => bench.desk.access.pause_project(&key),
        Ending::AllPaused => bench.desk.access.pause_all(),
        Ending::TurnedOff => bench.desk.access.disable().expect("turn off"),
        Ending::VaultSwitched => bench.desk.access.vault_left(true).expect("switch"),
        Ending::Quit => bench.desk.access.quit(),
        Ending::Logout => bench.desk.access.logout(),
        Ending::PairRevoked => bench.desk.access.revoke_client(&pair).expect("revoke"),
        Ending::ProjectRemoved => bench.desk.access.remove_project(&key).expect("remove"),
        Ending::Unbound => {
            let binding = bench.desk.access.project_bindings(&key.path, None)[0].id.clone();
            bench.desk.access.unbind(&binding).expect("unbind");
        }
        Ending::Rebound => bench.desk.bind(None, "sample", 1, "Password", cx),
        Ending::TemplateChanged => bench.desk.template(None, "SAMPLE={{sample}}\nEXTRA=1\n"),
        Ending::ProgramChanged => {
            fs::remove_file(&bench.tool).expect("remove");
            fs::copy("/bin/cat", &bench.tool).expect("replace the program");
        }
    }
    if keep && event.reason().spares_held_grant() {
        assert_eq!(bench.desk.access.held_grants(), 1, "{event:?} spares a marked grant");
        assert_eq!(bench.desk.access.held_value_digests(), [held]);
        assert!(bench.ended().is_empty());
        return;
    }
    // Put back what the event took away, so the same request can be asked again.
    match event {
        Ending::Locked | Ending::TurnedOff | Ending::VaultSwitched | Ending::Quit | Ending::Logout => {
            assert!(!bench.desk.access.enabled() && !bench.desk.access.serving_locked());
            bench.enable(cx);
        }
        Ending::IdleSuspended | Ending::AllPaused => bench.desk.access.resume(),
        Ending::ProjectPaused => bench.desk.access.resume_project(&key),
        Ending::PairRevoked => {
            pair = bench.desk.client(1, Role::Terminal, "Terminal again");
            bench.pair = pair.clone();
        }
        Ending::ProjectRemoved | Ending::Unbound => bench.desk.bind(None, "sample", 0, "Password", cx),
        _ => {}
    }
    bench.attach();
    let after = bench.run(2, &[ARGUMENT], cx);
    assert!(
        bench.prompts(&after, cx),
        "{event:?} (kept: {keep}): the next request asks"
    );
    assert!(bench.desk.access.grants().is_empty(), "{event:?}");
    // The holder is dropped with the grant, which wipes its values.
    assert_eq!(bench.desk.access.held_grants(), 0);
    assert!(bench.desk.access.held_value_digests().is_empty(), "{event:?}");
    assert_eq!(bench.ended(), [event.reason().as_str()], "{event:?} (kept: {keep})");
    assert!(bench.desk.access.history_rows().iter().any(|row| {
        row.operation == HistoryOperation::Grant(oxidevault_access::history::GrantKind::GrantEnded)
            && row.scope.ends_with(event.reason().as_str())
    }));
}

macro_rules! ending_events {
    ($($name:ident: $event:expr,)*) => {$(
        #[gpui::test]
        fn $name(cx: &mut TestAppContext) {
            for keep in [false, true] {
                ends($event, keep, cx);
            }
        }
    )*};
}

ending_events! {
    a_grant_ends_at_its_lifetime: Ending::Lifetime,
    a_grant_ends_at_its_use_count: Ending::UseCount,
    a_grant_ends_at_stop: Ending::Stopped,
    an_unmarked_grant_ends_at_lock_and_a_marked_one_stays: Ending::Locked,
    an_unmarked_grant_ends_at_idle_suspension_and_a_marked_one_stays: Ending::IdleSuspended,
    a_grant_ends_when_its_project_is_paused: Ending::ProjectPaused,
    a_grant_ends_when_every_project_is_paused: Ending::AllPaused,
    a_grant_ends_at_turn_off: Ending::TurnedOff,
    a_grant_ends_at_vault_switch: Ending::VaultSwitched,
    a_grant_ends_at_quit: Ending::Quit,
    a_grant_ends_at_logout: Ending::Logout,
    a_grant_ends_when_its_pair_is_revoked: Ending::PairRevoked,
    a_grant_ends_when_its_project_is_removed: Ending::ProjectRemoved,
    a_grant_ends_when_a_covered_binding_is_removed: Ending::Unbound,
    a_grant_ends_when_a_covered_binding_is_replaced: Ending::Rebound,
    a_grant_ends_when_its_template_changes: Ending::TemplateChanged,
    a_grant_ends_when_its_program_changes: Ending::ProgramChanged,
}

#[gpui::test]
fn a_marked_grant_ends_when_the_vault_value_it_holds_changes(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.grant(&[ARGUMENT], 900, true, cx);
    bench.desk.edit(
        0,
        |edit| edit.password = "synthetic-changed-value-33".to_owned().into(),
        cx,
    );
    // The broker's regular look at its grants ends it, with no request needed.
    assert!(bench.desk.tick(Instant::now(), cx));
    assert!(bench.desk.access.held_value_digests().is_empty());
    assert_eq!(bench.ended(), ["binding_changed"]);
    bench.attach();
    let sent = bench.run(2, &[ARGUMENT], cx);
    assert!(bench.prompts(&sent, cx));
}

#[gpui::test]
fn the_broker_checks_the_lifetime_and_each_option_ends_on_time(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    // Outside the allowed values nothing is created and the card still waits.
    let sent = bench.run(1, &["refused"], cx);
    for seconds in [0, 60, 299, 43_201, u32::MAX] {
        assert!(bench.approve(seconds, false, cx).is_err(), "{seconds} s");
        assert!(bench.desk.access.grants().is_empty() && bench.records().is_empty());
    }
    // Inside the guard time the answer is dropped as well.
    let now = Instant::now();
    let id = bench.desk.access.pending(now).expect("card").id;
    let early = {
        let access = &mut bench.desk.access;
        bench.desk.session.read_with(cx, |s, _| {
            access.approve_for(id, 900, false, s, now + ui::ALLOW_GUARD - Duration::from_millis(400))
        })
    };
    assert!(early.is_err() && bench.desk.access.grants().is_empty());
    assert!(sent.replies.try_recv().is_err(), "nothing was released");
    assert!(bench.prompts(&sent, cx), "the request still waited for an answer");

    // The four options and both ends of the custom range, each with its own use limit.
    let options = [
        (900, 100),
        (1_800, 200),
        (3_600, 400),
        (14_400, 1_600),
        (300, 100),
        (43_200, 4_800),
    ];
    for (seconds, uses) in options {
        let argument = seconds.to_string();
        let release = bench.grant(&[&argument], seconds, false, cx);
        assert!(matches!(release, Release::Granted { used: 1, use_limit, .. } if use_limit == uses));
    }
    let mut order = options;
    order.sort_unstable();
    let mut elapsed = 0;
    for (seconds, _) in order {
        let argument = seconds.to_string();
        // One second before the end it is served, and that use does not extend it.
        bench.advance(u64::from(seconds) - 1 - elapsed);
        let sent = bench.run(2, &[&argument], cx);
        assert_eq!(granted(covered(&sent)), 2, "{seconds} s");
        bench.advance(1);
        elapsed = u64::from(seconds);
        let sent = bench.run(2, &[&argument], cx);
        assert!(bench.prompts(&sent, cx), "{seconds} s: ended on time");
        assert_eq!(bench.ended().last().map(String::as_str), Some("lifetime"));
    }
    assert!(bench.desk.access.grants().is_empty());
}

#[gpui::test]
fn the_ninth_grant_is_refused_and_the_request_can_still_be_allowed_once(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    for index in 0..8 {
        assert!(!bench.desk.access.grant_cap_reached());
        bench.grant(&[&format!("plan-{index}")], 900, index % 2 == 0, cx);
    }
    assert!(bench.desk.access.grant_cap_reached());
    let ninth = bench.run(1, &["plan-8"], cx);
    assert!(bench.approve(900, false, cx).is_err());
    assert_eq!(bench.desk.access.grants().len(), 8);
    let now = Instant::now();
    let id = bench.desk.access.pending(now).expect("the card still waits").id;
    bench.desk.decide(id, true, now, cx).expect("allow once");
    assert!(matches!(
        ninth.reply(),
        Answer::Success(ResultBody::Released {
            release: Release::Approved,
            ..
        })
    ));
    // A stopped grant frees a place.
    let first = bench.desk.access.grants()[0].id;
    bench.desk.access.stop_grant(first).expect("stop");
    bench.grant(&["plan-9"], 900, false, cx);
    assert_eq!(bench.desk.access.stop_all_grants(), 8);
    assert!(bench.desk.access.held_value_digests().is_empty());
}

#[gpui::test]
fn a_use_under_a_grant_respects_the_pending_slot_of_its_pair(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.grant(&[ARGUMENT], 900, false, cx);
    let waiting = bench.run(1, &["another"], cx);
    assert!(matches!(waiting.result, Ok(None)));
    let journal = bench.desk.journal();
    // The pair's one slot is taken, so its covered request is refused and writes nothing.
    assert_eq!(bench.run(2, &[ARGUMENT], cx).code(), Some(Code::Busy));
    assert_eq!(bench.desk.journal(), journal);
    assert!(bench.prompts(&waiting, cx));
    assert_eq!(granted(covered(&bench.run(2, &[ARGUMENT], cx))), 2);
}

#[gpui::test]
fn while_locked_only_the_exact_plan_of_a_marked_grant_is_served(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let held = bench.value(0, cx);
    bench.grant(&["unmarked"], 900, false, cx);
    bench.grant(&[ARGUMENT], 900, true, cx);
    let browser = bench.desk.client(5, Role::Browser, "Browser");
    bench
        .desk
        .access
        .storage()
        .expect("store")
        .add_pair(Role::Terminal, "Known", &"ab".repeat(32))
        .expect("pair");
    assert_eq!(
        bench.desk.access.held_value_digests(),
        [held],
        "only the marked grant's value"
    );

    bench.desk.access.vault_left(false).expect("lock");
    assert!(bench.desk.access.serving_locked() && !bench.desk.access.enabled());
    assert_eq!(bench.ended(), ["locked"], "the unmarked grant ended at lock");
    assert_eq!(bench.desk.access.held_grants(), 1);
    assert_eq!(bench.desk.access.held_value_digests(), [held]);
    bench.attach();
    bench.desk.attach(5, &browser, Role::Browser);

    // The exact plan is released from the holder through intent, recheck and history.
    let intents = bench.desk.intents(HistoryOperation::Run);
    let op = bench.op(&[ARGUMENT]);
    let served = bench.locked(2, op);
    assert_eq!(granted(covered(&served)), 2);
    assert_eq!(sample(&served), held);
    assert_eq!(bench.desk.intents(HistoryOperation::Run), intents + 1);
    assert_eq!(bench.uses().last(), Some(&2));
    let ack = bench.locked(2, Operation::LaunchAck { request: "r1".into() });
    assert!(matches!(ack.result, Ok(Some(ResultBody::Authenticated))));
    let rows = bench.desk.access.history_rows();
    let run = rows
        .iter()
        .find(|row| row.operation == HistoryOperation::Run)
        .expect("the use");
    assert_eq!(run.outcome, HistoryOutcome::Delivered);

    // Everything else is answered `locked`, whatever it names.
    let project = bench.desk.project.to_str().expect("test path").to_owned();
    let absent = bench.desk.temp.path().join("absent");
    let refused = [
        (2, bench.op(&["other-argument"])),
        (2, bench.op(&[])),
        (2, bench.op(&["unmarked"])),
        (
            2,
            run_op(&bench.desk.project, Some("staging"), &bench.tool, &[ARGUMENT]),
        ),
        (2, run_op(&absent, None, &bench.tool, &[ARGUMENT])),
        (2, run_op(&bench.desk.project, None, Path::new("/bin/cat"), &[ARGUMENT])),
        (
            2,
            Operation::CheckBindings {
                project: project.clone(),
                environment: None,
            },
        ),
        (
            2,
            Operation::ShowProject {
                project: absent.to_str().expect("test path").into(),
                environment: None,
            },
        ),
        (2, Operation::ListProjects {}),
        (
            2,
            Operation::WorkflowStatus {
                project,
                binding: "sample".into(),
                revision: "0".repeat(40),
            },
        ),
        (
            5,
            Operation::PrepareFill {
                tab_id: 1,
                document_id: "d1".into(),
                origin: "https://login.example.com".into(),
                action: "https://login.example.com/login".into(),
                nonce: "n1".into(),
            },
        ),
        (5, Operation::RedeemFill { ticket: "t".repeat(64) }),
        (
            9,
            Operation::PairBegin {
                role: Role::Terminal,
                label: None,
            },
        ),
        (9, Operation::PairConfirm { code: "000000".into() }),
    ];
    let journal = bench.desk.journal();
    for (connection, op) in refused {
        let sent = bench.locked(connection, op);
        assert_eq!(sent.code(), Some(Code::Locked));
    }
    assert_eq!(bench.desk.journal(), journal, "a refused request writes nothing");
    assert!(bench.desk.access.pending(Instant::now()).is_none());
    // Another pair can authenticate, and is refused the same plan.
    let bearer = Bearer::new("ab".repeat(32)).expect("bearer");
    let login = bench.locked(
        7,
        Operation::Authenticate {
            role: Role::Terminal,
            bearer,
        },
    );
    assert!(matches!(login.result, Ok(Some(ResultBody::Authenticated))));
    let op = bench.op(&[ARGUMENT]);
    assert_eq!(bench.locked(7, op).code(), Some(Code::Locked));

    // The grant is stopped without a vault or a password. Its holder is wiped and the
    // endpoint closes with it.
    assert_eq!(bench.desk.access.stop_all_grants(), 1);
    assert!(bench.desk.access.held_value_digests().is_empty());
    assert!(!bench.desk.access.serving_locked() && bench.desk.access.server.is_none());
    assert_eq!(bench.ended(), ["locked", "stopped"]);
    // Local access closed with the last holder, yet the report still belongs to this vault:
    // the screen asks this before it shows the report at the next unlock.
    let scoped = {
        let access = &bench.desk.access;
        bench.desk.session.read_with(cx, |s, _| access.is_scoped_to(s))
    };
    assert!(scoped, "the report is for the vault that was locked");
    // What ran with nobody watching is reported once, with no value.
    let report = bench.desk.access.take_unlock_report();
    assert_eq!(report.len(), 1);
    assert_eq!(
        (report[0].count, report[0].arguments.clone()),
        (1, vec![ARGUMENT.to_owned()])
    );
    assert_eq!(report[0].ended, Some(GrantEndReason::Stopped));
    assert!(bench.desk.access.take_unlock_report().is_empty());
}

#[gpui::test]
fn the_endpoint_closes_when_the_last_holder_ends_while_locked(cx: &mut TestAppContext) {
    for cause in ["lifetime", "program_changed", "template_changed", "use_count"] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, true, cx);
        bench.desk.access.vault_left(false).expect("lock");
        bench.attach();
        let start = Instant::now();
        bench.desk.access.tick(None, start);
        assert_eq!(bench.desk.access.held_grants(), 1, "{cause}: nothing ends yet");
        match cause {
            "lifetime" => bench.advance(900),
            "program_changed" => {
                fs::remove_file(&bench.tool).expect("remove");
                fs::copy("/bin/cat", &bench.tool).expect("replace the program");
            }
            "template_changed" => bench.desk.template(None, "SAMPLE={{other}}\n"),
            _ => {
                let id = bench.desk.access.grants()[0].id;
                let grant = bench.desk.access.grants.get_mut(id).expect("grant");
                grant.used = grant.limit - 1;
                bench.attach();
                let op = bench.op(&[ARGUMENT]);
                let last = bench.locked(2, op);
                assert_eq!(granted(covered(&last)), 100);
                let ack = bench.locked(2, Operation::LaunchAck { request: "r1".into() });
                assert!(matches!(ack.result, Ok(Some(ResultBody::Authenticated))));
            }
        }
        // The holder is wiped when the grant ends.
        bench.desk.access.tick(None, start + GRANT_RECHECK);
        assert!(bench.desk.access.held_value_digests().is_empty(), "{cause}");
        assert_eq!(bench.ended(), [cause]);
        // Until the endpoint closes it serves nothing.
        if bench.desk.access.serving_locked() {
            bench.attach();
            let op = bench.op(&[ARGUMENT]);
            assert_eq!(bench.locked(2, op).code(), Some(Code::Locked), "{cause}");
        }
        bench.desk.access.tick(None, start + GRANT_RECHECK + CLOSE_SETTLE);
        bench
            .desk
            .access
            .tick(None, start + GRANT_RECHECK + CLOSE_SETTLE + CLOSE_SETTLE);
        assert!(
            !bench.desk.access.serving_locked() && bench.desk.access.server.is_none(),
            "{cause}"
        );
    }
}

#[gpui::test]
fn idle_suspension_serves_only_a_marked_grant_and_unlocking_another_vault_ends_it(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let held = bench.value(0, cx);
    bench.grant(&[ARGUMENT], 900, true, cx);
    bench.desk.access.suspend_idle();
    bench.attach();
    let served = bench.run(2, &[ARGUMENT], cx);
    assert_eq!(granted(covered(&served)), 2);
    assert_eq!(sample(&served), held);
    assert_eq!(bench.run(2, &["other-argument"], cx).code(), Some(Code::Suspended));
    // After a lock, the same vault joins the endpoint again and the grant goes on.
    bench.desk.access.vault_left(false).expect("lock");
    bench.enable(cx);
    assert!(bench.desk.access.enabled() && bench.desk.access.held_grants() == 1);
    bench.attach();
    assert_eq!(granted(covered(&bench.run(2, &[ARGUMENT], cx))), 3);
    assert_eq!(bench.desk.access.take_unlock_report()[0].count, 1);
    // Another vault never inherits a holder.
    bench.desk.access.vault_left(false).expect("lock");
    let other = desk_from("interop-sample.kdbx", cx);
    let access = &mut bench.desk.access;
    other.session.read_with(cx, |s, _| access.vault_opened(s));
    assert!(bench.desk.access.held_value_digests().is_empty() && !bench.desk.access.serving_locked());
    assert_eq!(bench.ended(), ["vault_switched"]);
}

#[gpui::test]
fn a_failed_history_write_refuses_the_use_and_ends_the_grant(cx: &mut TestAppContext) {
    // `passing`: journal writes that still succeed. 0 fails the intent, 1 the grant's use record.
    for (keep, passing) in [(false, 0), (true, 0), (true, 1)] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, keep, cx);
        let store = bench.desk.access.store.as_mut().expect("store");
        store.interrupt = Some(store::WriteStage::Appended);
        store.interrupt_after = passing;
        let sent = bench.run(2, &[ARGUMENT], cx);
        assert_eq!(sent.code(), Some(Code::Unavailable), "the use is refused");
        assert!(sent.replies.try_recv().is_err(), "no value left the desktop");
        assert!(bench.desk.access.grants().is_empty(), "the grant ended");
        assert!(bench.desk.access.held_value_digests().is_empty(), "the holder is wiped");
        assert_eq!(bench.uses(), [1], "no use was recorded");
        bench.desk.client_refused();
    }
    // A failed record at approval creates no grant and releases nothing.
    for passing in [0, 1, 2] {
        let mut bench = Bench::new(cx);
        let sent = bench.run(1, &[ARGUMENT], cx);
        let store = bench.desk.access.store.as_mut().expect("store");
        store.interrupt = Some(store::WriteStage::Appended);
        store.interrupt_after = passing;
        assert!(bench.approve(900, true, cx).is_err());
        assert!(matches!(sent.reply(), Answer::Failure(Code::Unavailable)));
        assert!(bench.desk.access.grants().is_empty() && bench.desk.access.held_value_digests().is_empty());
    }
}

#[gpui::test]
fn the_marker_comes_only_from_the_desktop_action_and_is_recorded(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.grant(&["plain"], 900, false, cx);
    bench.grant(&["kept"], 1_800, true, cx);
    let created: Vec<_> = bench
        .records()
        .into_iter()
        .filter(|record| record["kind"] == "grant_created")
        .collect();
    assert_eq!(created[0]["after_lock"], false);
    assert_eq!(created[1]["after_lock"], true);
    assert_eq!(created[1]["use_limit"], 200);
    let rows = bench.desk.access.grants();
    assert_eq!(rows.iter().map(|row| row.held).collect::<Vec<_>>(), [false, true]);
    // A use by the client changes neither the marker nor the end.
    let before = (rows[0].expires_at, rows[0].remaining);
    assert_eq!(granted(covered(&bench.run(2, &["plain"], cx))), 2);
    let rows = bench.desk.access.grants();
    assert_eq!((rows[0].expires_at, rows[0].remaining), before);
    assert!(!rows[0].held && bench.desk.access.held_grants() == 1);
}

/// Every regular file below the access directory, as bytes.
fn files(root: &Path) -> Vec<Vec<u8>> {
    let mut found = vec![];
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).expect("list").map(|e| e.expect("entry")) {
            let kind = entry.file_type().expect("type");
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                found.push(fs::read(entry.path()).expect("read"));
            }
        }
    }
    found
}

fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|window| window == needle)
}

#[gpui::test]
fn no_grant_state_reaches_a_file_and_a_restart_leaves_no_grant(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let id = bench.desk.entries[0];
    // The bound value, read once to search for it. It is never printed.
    let secret = bench.desk.session.read_with(cx, |s, _| {
        let service = s.access_service().expect("unlocked");
        service.read_access_field(id, "Password", clock()).expect("field")
    });
    let profile = bench.desk.temp.path().join("profile");
    let program = bench.tool.to_str().expect("test path").to_owned();
    let scan = |stage: &str| {
        let files = files(&profile);
        assert!(files.len() >= 2, "journal and lock file");
        for bytes in &files {
            assert!(
                !contains(bytes, secret.as_str().as_bytes()),
                "{stage}: a value reached a file"
            );
            for marker in [ARGUMENT, program.as_str()] {
                assert!(!contains(bytes, marker.as_bytes()), "{stage}: the plan reached a file");
            }
            // Members of the in-memory grant. History holds only the contract's records.
            for member in [
                "expires_at",
                "ends",
                "argv",
                "arguments",
                "identity",
                "holder",
                "terms",
                "keys",
                "program",
                "used",
                "limit",
                "unattended",
                "digest_of",
                "scope",
            ] {
                assert!(
                    !contains(bytes, format!("\"{member}\"").as_bytes()),
                    "{stage}: grant member {member} reached a file"
                );
            }
        }
    };
    bench.grant(&[ARGUMENT], 900, true, cx);
    scan("created");
    assert_eq!(granted(covered(&bench.run(2, &[ARGUMENT], cx))), 2);
    scan("used");
    bench.desk.access.vault_left(false).expect("lock");
    bench.attach();
    let op = bench.op(&[ARGUMENT]);
    assert_eq!(granted(covered(&bench.locked(2, op))), 3);
    scan("used while locked");
    bench.desk.access.stop_all_grants();
    scan("ended");

    // A new desktop process over the same directory has no grant and asks.
    let Bench {
        mut desk, pair, tool, ..
    } = bench;
    desk.access = DesktopAccess::at(profile.clone());
    let access = &mut desk.access;
    desk.session.read_with(cx, |s, _| access.enable(s)).expect("enable");
    assert!(desk.access.grants().is_empty() && desk.access.held_value_digests().is_empty());
    desk.attach(2, &pair, Role::Terminal);
    let project = desk.project.clone();
    let sent = desk.send(2, run_op(&project, None, &tool, &[ARGUMENT]), cx);
    assert!(matches!(sent.result, Ok(None)) && desk.access.pending(Instant::now()).is_some());
    scan("restarted");
}

#[gpui::test]
fn pairing_adding_a_project_a_fill_and_a_workflow_lookup_still_ask(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.desk.template(None, "SAMPLE={{sample}}\nCI={{ci_status}}\n");
    bench.desk.bind(None, "ci_status", 0, "Password", cx);
    let (key, entry) = (bench.desk.key(None), bench.desk.entries[0]);
    {
        let access = &mut bench.desk.access;
        bench.desk.session.read_with(cx, |s, _| {
            let workflow = BindingPurpose::Workflow {
                owner: "fixture".into(),
                repo: "sample".into(),
                workflow: "check.yml".into(),
            };
            let picker = BindingProject::open(&key).expect("picker");
            access
                .bind(s, &picker, "ci_status", entry, "Password", workflow)
                .expect("bind");
        });
    }
    bench.attach();
    let browser = bench.desk.client(5, Role::Browser, "Browser");
    bench.grant(&[ARGUMENT], 14_400, true, cx);
    assert_eq!(granted(covered(&bench.run(2, &[ARGUMENT], cx))), 2);
    let now = Instant::now();

    // A workflow-status lookup by the same pair for the same project.
    let lookup = bench.desk.send(
        2,
        Operation::WorkflowStatus {
            project: key.path.to_str().expect("test path").into(),
            binding: "ci_status".into(),
            revision: "0".repeat(40),
        },
        cx,
    );
    assert!(matches!(lookup.result, Ok(None)));
    let card = bench.desk.access.pending(now).expect("workflow card");
    assert!(card.heading.contains("workflow") && card.run.is_none());
    bench.desk.decide(card.id, false, now, cx).expect("deny");

    // Adding a project.
    let unknown = bench.desk.temp.path().canonicalize().expect("temp").join("unknown");
    let show = bench.desk.show(2, &unknown, None, cx);
    assert!(show.shown());
    let asked = bench.desk.access.project_requests(now);
    assert_eq!(asked.len(), 1, "the project request waits for the person");
    bench.desk.access.decline_project(asked[0].id, now).expect("decline");

    // A fill, from a browser pair.
    let _ = browser;
    let fill = bench.desk.fill(5, cx);
    assert!(matches!(fill.result, Ok(None)));
    let card = bench.desk.access.pending(now).expect("fill card");
    assert!(card.heading.contains("login"));
    bench.desk.decide(card.id, false, now, cx).expect("deny");

    // Pairing.
    bench.desk.access.pair(Role::Terminal, "New terminal", now);
    let begin = bench.desk.send(
        9,
        Operation::PairBegin {
            role: Role::Terminal,
            label: None,
        },
        cx,
    );
    let Ok(Some(ResultBody::PairCode { code })) = &begin.result else {
        panic!("no pairing code");
    };
    let confirm = bench.desk.send(9, Operation::PairConfirm { code: code.clone() }, cx);
    assert!(matches!(confirm.result, Ok(None)));
    let card = bench.desk.access.pending(now).expect("pair card");
    assert!(card.heading.starts_with("Pair"));
    bench.desk.decide(card.id, false, now, cx).expect("deny");
    // The grant was not widened and is still there.
    assert_eq!(bench.desk.access.grants().len(), 1);
}

#[gpui::test]
fn a_paused_project_is_refused_and_the_others_are_served(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.desk.template(Some("staging"), "SAMPLE={{sample}}\n");
    bench.desk.bind(Some("staging"), "sample", 0, "Password", cx);
    bench.attach();
    let (default, staging) = (bench.desk.key(None), bench.desk.key(Some("staging")));
    let project = default.path.to_str().expect("test path").to_owned();
    let check = |environment: Option<&str>| Operation::CheckBindings {
        project: project.clone(),
        environment: environment.map(str::to_owned),
    };
    bench.grant(&[ARGUMENT], 900, true, cx);
    bench.desk.access.pause_project(&default);
    bench.attach();
    assert!(bench.desk.access.project_paused(&default) && !bench.desk.access.project_paused(&staging));
    assert!(bench.desk.access.grants().is_empty());
    assert_eq!(bench.ended(), ["paused"]);
    assert_eq!(bench.run(2, &[ARGUMENT], cx).code(), Some(Code::Suspended));
    assert_eq!(bench.desk.send(2, check(None), cx).code(), Some(Code::Suspended));
    assert!(bench.desk.access.pending(Instant::now()).is_none());
    // The other environment of the folder is not paused.
    assert!(matches!(
        bench.desk.send(2, check(Some("staging")), cx).result,
        Ok(Some(ResultBody::Bindings { .. }))
    ));
    let other = run_op(&default.path, Some("staging"), &bench.tool, &[ARGUMENT]);
    let sent = bench.desk.send(2, other, cx);
    assert!(bench.prompts(&sent, cx));
    // The listing names the paused row.
    let listed = bench.desk.send(2, Operation::ListProjects {}, cx);
    let Ok(Some(ResultBody::Projects { projects, .. })) = &listed.result else {
        panic!("no listing");
    };
    assert_eq!(
        projects.iter().map(|row| row.state).collect::<Vec<_>>(),
        [protocol::ProjectState::Paused, protocol::ProjectState::Active]
    );
    bench.desk.access.resume_project(&default);
    let sent = bench.run(2, &[ARGUMENT], cx);
    assert!(bench.prompts(&sent, cx));

    // Pause for every project.
    bench.grant(&[ARGUMENT], 900, true, cx);
    bench.desk.access.pause_all();
    bench.attach();
    assert!(bench.desk.access.suspended() && bench.desk.access.held_value_digests().is_empty());
    for environment in [None, Some("staging")] {
        let op = run_op(&default.path, environment, &bench.tool, &[ARGUMENT]);
        assert_eq!(bench.desk.send(2, op, cx).code(), Some(Code::Suspended));
        assert_eq!(bench.desk.send(2, check(environment), cx).code(), Some(Code::Suspended));
    }
    bench.desk.access.resume();
    let sent = bench.run(2, &[ARGUMENT], cx);
    assert!(bench.prompts(&sent, cx));
}

#[gpui::test]
fn a_terminal_pair_lists_projects_without_any_value_and_a_browser_pair_is_refused(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.desk.template(
        None,
        "SAMPLE={{sample}}\nOTHER={{unbound}}\nPLAIN=synthetic-literal-19\n",
    );
    bench.desk.template(Some("staging"), "SAMPLE={{sample}}\n");
    bench.desk.bind(Some("staging"), "sample", 1, "Password", cx);
    bench.attach();
    let broken = bench.desk.temp.path().canonicalize().expect("temp").join("broken");
    fs::create_dir(&broken).expect("project");
    fs::write(broken.join(".env.oxidevault"), "SAMPLE={{sample}}\n").expect("template");
    {
        let access = &mut bench.desk.access;
        bench
            .desk
            .session
            .read_with(cx, |s, _| access.add_project(s, &broken, None))
            .expect("add");
    }
    fs::write(broken.join(".env.oxidevault"), "PATH={{sample}}\n").expect("a template that cannot be used");
    let values = [bench.value(0, cx), bench.value(1, cx)];
    let secrets: Vec<_> = [0, 1]
        .map(|entry| {
            let id = bench.desk.entries[entry];
            bench.desk.session.read_with(cx, |s, _| {
                s.access_service()
                    .expect("unlocked")
                    .read_access_field(id, "Password", clock())
                    .expect("field")
            })
        })
        .into();
    assert_ne!(values[0], values[1]);

    let listed = bench.desk.send(2, Operation::ListProjects {}, cx);
    let Ok(Some(body)) = listed.result else {
        panic!("no listing");
    };
    // The frame a client would read holds names and states only.
    let reply = Reply::success("r1", body).expect("inside the contract's bounds");
    let mut frame = vec![];
    protocol::write_reply(&mut frame, &reply).expect("frame");
    for secret in &secrets {
        assert!(!contains(&frame, secret.as_str().as_bytes()), "a value was listed");
    }
    for absent in ["synthetic-literal-19", "Password", "title", "entry", "field", "PLAIN"] {
        assert!(!contains(&frame, absent.as_bytes()), "{absent} was listed");
    }
    let Answer::Success(ResultBody::Projects { projects, truncated }) = reply.into_outcome() else {
        panic!("not a listing");
    };
    assert!(!truncated);
    let project = bench.desk.project.to_str().expect("test path").to_owned();
    let rows: Vec<_> = projects
        .iter()
        .map(|row| {
            let aliases: Vec<_> = row
                .aliases
                .iter()
                .map(|a| (a.name.as_str(), a.key.as_str(), a.state))
                .collect();
            (row.project.as_str(), row.environment.as_deref(), row.state, aliases)
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                broken.to_str().expect("test path"),
                None,
                protocol::ProjectState::Unreadable,
                vec![]
            ),
            (
                project.as_str(),
                None,
                protocol::ProjectState::Active,
                vec![
                    ("unbound", "OTHER", BindingState::Missing),
                    ("sample", "SAMPLE", BindingState::Ready)
                ]
            ),
            (
                project.as_str(),
                Some("staging"),
                protocol::ProjectState::Active,
                vec![("sample", "SAMPLE", BindingState::Ready)]
            ),
        ]
    );
    // A browser pair, and a connection with no pair, are refused.
    bench.desk.client(5, Role::Browser, "Browser");
    assert_eq!(
        bench.desk.send(5, Operation::ListProjects {}, cx).code(),
        Some(Code::WrongCapability)
    );
    assert_eq!(
        bench.desk.send(9, Operation::ListProjects {}, cx).code(),
        Some(Code::Unpaired)
    );
}

#[gpui::test]
fn the_label_a_client_sends_at_pairing_is_stored_with_the_pair_and_listed(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let now = Instant::now();
    for (connection, label) in [(11, Some("editor-2")), (12, None)] {
        bench.desk.access.pair(Role::Terminal, "Desk label", now);
        let begin = bench.desk.send(
            connection,
            Operation::PairBegin {
                role: Role::Terminal,
                label: label.map(str::to_owned),
            },
            cx,
        );
        let Ok(Some(ResultBody::PairCode { code })) = &begin.result else {
            panic!("no pairing code");
        };
        let confirm = bench
            .desk
            .send(connection, Operation::PairConfirm { code: code.clone() }, cx);
        let card = bench.desk.access.pending(now).expect("pair card");
        bench.desk.decide(card.id, true, now, cx).expect("allow");
        assert!(matches!(confirm.reply(), Answer::Success(ResultBody::Paired { .. })));
        let stored = bench.desk.access.clients().pop().expect("the new pair");
        assert_eq!(
            (stored.label.as_str(), stored.client_label.as_deref()),
            ("Desk label", label)
        );
    }
    // A label outside the shared rule is refused where it would be stored.
    bench.desk.access.pair(Role::Terminal, "Desk label", now);
    let bad = bench.desk.send(
        13,
        Operation::PairBegin {
            role: Role::Terminal,
            label: Some("../x".into()),
        },
        cx,
    );
    assert_eq!(bad.code(), Some(Code::InvalidRequest));
    assert!(
        bench
            .desk
            .access
            .storage()
            .expect("store")
            .add_labelled_pair(Role::Terminal, "x", Some("A b"), "t")
            .is_err()
    );
    // The label survives a restart, and a pair without one stores no member for it.
    let journal = bench.desk.journal();
    let last = journal.lines().last().expect("state");
    assert_eq!(last.matches("\"client\":\"editor-2\"").count(), 1);
    assert_eq!(last.matches("\"client\"").count(), 1);
}

/// Two plans with separate bindings: the default environment reads entry 0 and `staging`
/// reads entry 1. Returns the staging request.
fn two_plans(bench: &mut Bench, keep: bool, cx: &mut TestAppContext) {
    bench.desk.template(Some("staging"), "SAMPLE={{sample}}\n");
    bench.desk.bind(Some("staging"), "sample", 1, "Password", cx);
    bench.attach();
    bench.grant(&[ARGUMENT], 900, keep, cx);
    let sent = bench.desk.send(1, staging(bench), cx);
    assert!(matches!(sent.result, Ok(None)));
    bench.approve(900, keep, cx).expect("allow for a time");
    assert_eq!(bench.desk.access.grants().len(), 2);
}

fn staging(bench: &Bench) -> Operation {
    run_op(&bench.desk.project, Some("staging"), &bench.tool, &[ARGUMENT])
}

/// What the desktop does around a save or another vault action: suspend, let the vault
/// change, and serve again when the person resumes.
fn vault_action(bench: &mut Bench, change: impl FnOnce(&mut Bench, &mut TestAppContext), cx: &mut TestAppContext) {
    bench.desk.access.suspend();
    change(bench, cx);
    bench.desk.access.resume();
    bench.desk.tick(Instant::now(), cx);
    bench.attach();
}

#[gpui::test]
fn an_unrelated_save_keeps_every_grant_and_the_next_request_is_still_covered(cx: &mut TestAppContext) {
    for keep in [false, true] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, keep, cx);
        let held = bench.desk.access.held_value_digests();
        // Another entry is edited and saved. The bound entry is not touched.
        vault_action(
            &mut bench,
            |bench, cx| {
                bench
                    .desk
                    .edit(1, |edit| edit.title = "Synthetic renamed entry".into(), cx);
            },
            cx,
        );
        assert_eq!(bench.desk.access.grants().len(), 1, "kept: {keep}");
        assert!(bench.ended().is_empty());
        assert_eq!(bench.desk.access.held_value_digests(), held);
        let sent = bench.run(2, &[ARGUMENT], cx);
        assert_eq!(granted(covered(&sent)), 2, "covered with no prompt (kept: {keep})");
        assert!(bench.desk.access.pending(Instant::now()).is_none());
        assert_eq!(sample(&sent), bench.value(0, cx));
    }
}

#[gpui::test]
fn a_request_during_a_vault_action_is_refused_even_under_a_grant(cx: &mut TestAppContext) {
    for keep in [false, true] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, keep, cx);
        bench.desk.access.suspend();
        bench.attach();
        let journal = bench.desk.journal();
        assert_eq!(
            bench.run(2, &[ARGUMENT], cx).code(),
            Some(Code::Suspended),
            "kept: {keep}"
        );
        assert_eq!(bench.run(2, &["other"], cx).code(), Some(Code::Suspended));
        assert_eq!(bench.desk.journal(), journal, "nothing was recorded or released");
        // The suspension itself ended nothing, and looking at the grants ends nothing.
        bench.desk.tick(Instant::now() + GRANT_RECHECK, cx);
        assert_eq!(bench.desk.access.grants().len(), 1);
        assert!(bench.ended().is_empty());
        // The person's own Pause is the path that ends grants.
        bench.desk.access.resume();
        bench.desk.access.pause_all();
        assert!(bench.desk.access.grants().is_empty() && bench.desk.access.held_value_digests().is_empty());
        assert_eq!(bench.ended(), ["paused"]);
    }
}

#[gpui::test]
fn an_edit_of_a_bound_field_ends_exactly_that_grant_and_wipes_its_holder(cx: &mut TestAppContext) {
    for keep in [false, true] {
        let mut bench = Bench::new(cx);
        two_plans(&mut bench, keep, cx);
        let other = bench.value(1, cx);
        vault_action(
            &mut bench,
            |bench, cx| {
                bench.desk.edit(
                    0,
                    |edit| edit.password = "synthetic-changed-value-33".to_owned().into(),
                    cx,
                );
            },
            cx,
        );
        // Only the grant whose own binding points at the edited field is over.
        let rows = bench.desk.access.grants();
        assert_eq!(rows.len(), 1, "kept: {keep}");
        assert_eq!(rows[0].project.environment.as_deref(), Some("staging"));
        assert_eq!(bench.ended(), ["binding_changed"]);
        assert_eq!(
            bench.desk.access.held_value_digests(),
            if keep { vec![other] } else { vec![] }
        );
        let sent = bench.desk.send(2, staging(&bench), cx);
        assert_eq!(granted(covered(&sent)), 2, "the other grant is still used");
        assert_eq!(sample(&sent), other);
        let sent = bench.run(2, &[ARGUMENT], cx);
        assert!(bench.prompts(&sent, cx), "the edited plan asks again");
    }
}

#[gpui::test]
fn a_deleted_bound_entry_ends_its_grant_and_no_other(cx: &mut TestAppContext) {
    for keep in [false, true] {
        let mut bench = Bench::new(cx);
        two_plans(&mut bench, keep, cx);
        let other = bench.value(1, cx);
        let id = bench.desk.entries[0];
        vault_action(
            &mut bench,
            |bench, cx| {
                bench.desk.session.update(cx, |s, cx| {
                    s.execute(Command::DeleteEntry(id), cx).expect("delete the bound entry");
                });
            },
            cx,
        );
        assert_eq!(bench.ended(), ["binding_changed"], "kept: {keep}");
        assert_eq!(
            bench.desk.access.held_value_digests(),
            if keep { vec![other] } else { vec![] }
        );
        assert_eq!(granted(covered(&bench.desk.send(2, staging(&bench), cx))), 2);
        // The same request can no longer be served at all: its binding has no entry.
        assert_eq!(bench.run(2, &[ARGUMENT], cx).code(), Some(Code::MissingBinding));
    }
}

#[gpui::test]
fn a_comparison_that_cannot_be_made_ends_the_grant(cx: &mut TestAppContext) {
    // The bound field is removed from its entry, so there is nothing to compare with.
    for keep in [false, true] {
        let (mut desk, _) = Desk::ready(cx);
        desk.edit(
            0,
            |edit| {
                edit.custom_fields.push(CustomField {
                    name: "Synthetic token".into(),
                    value: "synthetic-marker-value".to_owned().into(),
                    protected: true,
                });
            },
            cx,
        );
        desk.bind(None, "sample", 0, "Synthetic token", cx);
        let pair = desk.access.clients()[0].id.clone();
        let tool = desk.temp.path().canonicalize().expect("temp").join("tool");
        fs::copy("/bin/echo", &tool).expect("private program");
        let clock = Arc::new(AtomicU64::new(1_000));
        desk.access.set_grant_clock(clock.clone());
        let mut bench = Bench {
            desk,
            pair,
            tool,
            clock,
        };
        bench.attach();
        bench.grant(&[ARGUMENT], 900, keep, cx);
        vault_action(
            &mut bench,
            |bench, cx| bench.desk.edit(0, |edit| edit.custom_fields.clear(), cx),
            cx,
        );
        assert!(bench.desk.access.grants().is_empty(), "kept: {keep}");
        assert!(bench.desk.access.held_value_digests().is_empty());
        assert_eq!(bench.ended(), ["binding_changed"]);
    }
    // A mark that is missing for a binding is a failed comparison too.
    let mut bench = Bench::new(cx);
    bench.grant(&[ARGUMENT], 900, true, cx);
    let id = bench.desk.access.grants()[0].id;
    bench.desk.access.grants.get_mut(id).expect("grant").terms.marks.clear();
    bench.desk.access.grants_checked = None;
    bench.desk.tick(Instant::now(), cx);
    assert!(bench.desk.access.grants().is_empty() && bench.desk.access.held_value_digests().is_empty());
    assert_eq!(bench.ended(), ["binding_changed"]);
}

#[gpui::test]
fn a_connection_with_an_unacknowledged_release_is_refused_until_it_acknowledges(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.grant(&[ARGUMENT], 900, false, cx);
    let pending = |bench: &Bench| {
        let journal = bench.desk.journal();
        journal
            .lines()
            .last()
            .expect("state")
            .matches("\"outcome\":\"intent\"")
            .count()
    };
    let first = bench.desk.send(2, bench.op(&[ARGUMENT]), cx);
    assert_eq!(granted(covered(&first)), 2);
    // The approved release on connection 1 and this one are both unacknowledged.
    let open = pending(&bench);
    assert_eq!(open, 2);
    // No acknowledgement: the same connection gets nothing more, however often it asks.
    for _ in 0..3 {
        let again = bench.desk.send(2, bench.op(&[ARGUMENT]), cx);
        assert_eq!(again.code(), Some(Code::Busy));
        assert!(again.replies.try_recv().is_err(), "no value left the desktop");
    }
    assert_eq!(bench.uses(), [1, 2], "a refused request is not a use");
    assert_eq!(
        pending(&bench),
        open,
        "no unresolved record was added by a refused request"
    );
    let ack = bench.desk.send(2, Operation::LaunchAck { request: "r1".into() }, cx);
    assert!(matches!(ack.result, Ok(Some(ResultBody::Authenticated))));
    assert_eq!(pending(&bench), open - 1);
    let next = bench.desk.send(2, bench.op(&[ARGUMENT]), cx);
    assert_eq!(granted(covered(&next)), 3);
}

#[gpui::test]
fn after_unlock_a_held_value_that_no_longer_matches_the_vault_is_never_served(cx: &mut TestAppContext) {
    // The field changes while the grant is held and local access has not been rejoined.
    // Each row is one moment at which the broker first sees the open vault again.
    for seen_at in ["unlock", "tick", "request"] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, true, cx);
        bench.desk.access.vault_left(false).expect("lock");
        assert_eq!(bench.desk.access.held_grants(), 1);
        bench.attach();
        let served = bench.locked(2, bench.op(&[ARGUMENT]));
        assert_eq!(granted(covered(&served)), 2, "served from the holder while locked");
        if seen_at != "unlock" {
            // Unlocked with the value unchanged: the grant stays.
            let access = &mut bench.desk.access;
            bench.desk.session.read_with(cx, |s, _| access.vault_opened(s));
            assert_eq!(bench.desk.access.held_grants(), 1, "{seen_at}");
            assert!(bench.desk.access.serving_locked(), "local access was not rejoined");
        }
        bench.desk.edit(
            0,
            |edit| edit.password = "synthetic-rotated-value-58".to_owned().into(),
            cx,
        );
        match seen_at {
            "unlock" => {
                let access = &mut bench.desk.access;
                bench.desk.session.read_with(cx, |s, _| access.vault_opened(s));
            }
            "tick" => {
                bench.desk.tick(Instant::now(), cx);
            }
            _ => {
                bench.attach();
                bench.settle(2, cx);
                let op = bench.op(&[ARGUMENT]);
                let sent = bench.desk.send(2, op, cx);
                assert_eq!(sent.code(), Some(Code::Locked), "the old value is not released");
                assert!(sent.replies.try_recv().is_err());
            }
        }
        assert_eq!(bench.desk.access.held_grants(), 0, "{seen_at}");
        assert!(
            bench.desk.access.held_value_digests().is_empty(),
            "{seen_at}: holder wiped"
        );
        assert_eq!(
            bench.ended().last().map(String::as_str),
            Some("binding_changed"),
            "{seen_at}"
        );
    }
}

#[gpui::test]
fn while_locked_a_failed_history_write_and_a_quit_each_end_the_held_grant(cx: &mut TestAppContext) {
    // A use that cannot be recorded is refused, and the grant and its holder are gone.
    for passing in [0, 1] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, true, cx);
        bench.desk.access.vault_left(false).expect("lock");
        bench.attach();
        let store = bench.desk.access.store.as_mut().expect("store");
        store.interrupt = Some(store::WriteStage::Appended);
        store.interrupt_after = passing;
        let sent = bench.locked(2, bench.op(&[ARGUMENT]));
        assert_eq!(sent.code(), Some(Code::Unavailable), "the use is refused");
        assert!(sent.replies.try_recv().is_err(), "no value left the desktop");
        assert_eq!(bench.desk.access.held_grants(), 0);
        assert!(bench.desk.access.held_value_digests().is_empty());
        assert_eq!(bench.uses(), [1], "no use was recorded");
    }
    // Quit and logout while locked end every held grant and close the endpoint.
    for logout in [false, true] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, true, cx);
        bench.desk.access.vault_left(false).expect("lock");
        assert!(bench.desk.access.serving_locked());
        if logout {
            bench.desk.access.logout();
        } else {
            bench.desk.access.quit();
        }
        assert!(bench.desk.access.held_value_digests().is_empty());
        assert!(!bench.desk.access.serving_locked() && !bench.desk.access.enabled());
        assert!(bench.desk.access.grants().is_empty());
    }
}

#[gpui::test]
fn the_run_card_names_every_literal_key_with_its_text_and_leaves_a_neutral_heading(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.desk.template(
        None,
        "SAMPLE={{sample}}\nPLAIN=synthetic-literal-19\nHTTPS_PROXY=proxy.synthetic.invalid\n",
    );
    let _sent = bench.run(1, &[ARGUMENT], cx);
    let now = Instant::now();
    let card = bench.desk.access.pending(now).expect("run card");
    // A timed approval may be chosen on this card, so it never promises a single use.
    assert!(!card.heading.contains("once"), "{}", card.heading);
    let run = card.run.expect("run summary");
    let literals: Vec<_> = run
        .literals
        .iter()
        .map(|literal| (literal.key.as_str(), literal.value.as_str()))
        .collect();
    assert_eq!(
        literals,
        [
            ("HTTPS_PROXY", "proxy.synthetic.invalid"),
            ("PLAIN", "synthetic-literal-19")
        ]
    );
    // A vault-bound key is a value row and carries no text.
    assert_eq!(run.values.len(), 1);
    assert_eq!(run.values[0].key, "SAMPLE");
}

#[gpui::test]
fn activating_the_window_starts_the_guard_again_in_the_broker_and_a_foreign_vault_is_not_scoped(
    cx: &mut TestAppContext,
) {
    let mut bench = Bench::new(cx);
    let _sent = bench.run(1, &[ARGUMENT], cx);
    let shown = Instant::now();
    let id = bench.desk.access.pending(shown).expect("card").id;
    let later = shown + Duration::from_secs(30);
    assert!(bench.desk.access.queue.shown_for(id, later).expect("shown") >= Duration::from_secs(30));
    bench.desk.access.window_activated(later);
    assert_eq!(bench.desk.access.queue.shown_for(id, later), Some(Duration::ZERO));
    // A timed approval is refused until the guard has run again from the activation.
    let early = {
        let access = &mut bench.desk.access;
        bench.desk.session.read_with(cx, |s, _| {
            access.approve_for(id, 900, false, s, later + Duration::from_millis(100))
        })
    };
    assert!(early.is_err(), "held back after the window came forward");
    let scoped = {
        let access = &bench.desk.access;
        bench.desk.session.read_with(cx, |s, _| access.is_scoped_to(s))
    };
    assert!(scoped, "the vault local access runs for");
    // Coming forward restarts the guard only. The request still ends 60 seconds after it
    // was first shown, however often the window is brought forward.
    bench.desk.access.window_activated(shown + Duration::from_secs(59));
    assert!(bench.desk.access.pending(shown + Duration::from_secs(59)).is_some());
    assert!(bench.desk.access.pending(shown + Duration::from_secs(60)).is_none());
}
