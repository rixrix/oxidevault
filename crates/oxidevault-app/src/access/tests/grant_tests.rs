//! Broker tests for approvals for a limited time, client labels and project listing.
//! Values are compared by digest and never printed.
// @see docs/specs/320-approvals/spec.md [FR-3] [FR-4] [NFR-1]
// @see docs/specs/320-approvals/design.md [DES-GRANT]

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
        masking: Masking::Off,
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
        Ending::ProjectPaused => bench.desk.access.pause_project(&key, Instant::now()),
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
    assert_eq!(bench.ended(), [grants::ENTRY_CHANGED.as_str()]);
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

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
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
                fields: FillFields::Both,
            },
        ),
        (5, Operation::RedeemFill { ticket: "t".repeat(64) }),
        (
            9,
            Operation::PairBegin {
                pairing_use: None,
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
            build: "synthetic-build".into(),
        },
    );
    assert!(matches!(login.result, Ok(Some(ResultBody::Session { .. }))));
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

// @see docs/specs/320-approvals/spec.md [FR-2]
// @see docs/specs/320-approvals/design.md [DES-RELEASE]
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
                "salt",
                "marks",
                "revisions",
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
    // The grant's salt in each form a file or a debug line could hold it. The entry
    // revisions it keys cannot be read out at all, and print as a placeholder.
    let grant = bench.desk.access.grants.iter().next().expect("grant");
    let salt = [
        data_encoding::HEXLOWER.encode(&grant.terms.salt),
        serde_json::to_string(&grant.terms.salt).expect("array form"),
    ];
    let revisions = format!("{:?}", grant.terms.revisions);
    assert!(revisions.contains("[redacted]") && !revisions.contains(&salt[0]));
    let no_salt = |access: &DesktopAccess, stage: &str| {
        let rows = format!("{:?}", access.history_rows());
        for form in &salt {
            assert!(!rows.contains(form.as_str()), "{stage}: the salt reached history");
            for bytes in files(&profile) {
                assert!(!contains(&bytes, form.as_bytes()), "{stage}: the salt reached a file");
            }
        }
    };
    no_salt(&bench.desk.access, "created");
    assert_eq!(granted(covered(&bench.run(2, &[ARGUMENT], cx))), 2);
    scan("used");
    no_salt(&bench.desk.access, "used");
    bench.desk.access.vault_left(false).expect("lock");
    bench.attach();
    let op = bench.op(&[ARGUMENT]);
    assert_eq!(granted(covered(&bench.locked(2, op))), 3);
    scan("used while locked");
    bench.desk.access.stop_all_grants();
    scan("ended");
    no_salt(&bench.desk.access, "ended");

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
            pairing_use: None,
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
fn pausing_a_project_uses_the_desktop_clock(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let op = bench.op(&[ARGUMENT]);
    let key = bench.desk.key(None);
    let (route, _peer, replies) = Route::for_test(1, "r1");
    // The test desktop can lag the host clock while waiting for another test.
    let now = Instant::now() - policy::TIMEOUT;
    let access = &mut bench.desk.access;
    let result = bench
        .desk
        .session
        .read_with(cx, |s, _| access.request(Some(s), &Arc::new(route), op, now));
    assert!(matches!(result, Ok(None)));
    assert_eq!(access.pending_approvals(now), 1);
    access.pause_project(&key, now);
    assert!(matches!(
        replies.try_recv().expect("pause reply").1.into_outcome(),
        Answer::Failure(Code::Suspended)
    ));
    assert_eq!(access.pending_approvals(now), 0);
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
    bench.desk.access.pause_project(&default, Instant::now());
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
                pairing_use: None,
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
            pairing_use: None,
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
            .add_labelled_pair(Role::Terminal, "x", Some("A b"), None, "t")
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
        assert_eq!(bench.ended(), [grants::ENTRY_CHANGED.as_str()]);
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
        assert_eq!(bench.ended(), [grants::ENTRY_CHANGED.as_str()], "kept: {keep}");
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
        assert_eq!(bench.ended(), [grants::ENTRY_CHANGED.as_str()]);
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

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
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
            Some(grants::ENTRY_CHANGED.as_str()),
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

// ---- Grant clock, entry change and user switch ------------------------------------------

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// A lifetime is elapsed time on the injected raw clock. The wall clock reaches a
/// grant as the end it shows, so moving that end as a wall clock set back or forward must
/// change nothing about when the grant ends.
#[gpui::test]
fn a_grant_ends_after_its_elapsed_time_whatever_the_wall_clock_shows(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let set_wall = |bench: &mut Bench, ordinal: u64, shift: i64| {
        let grant = bench.desk.access.grants.get_mut(ordinal).expect("grant");
        grant.terms.expires_at = grant.terms.expires_at.saturating_add_signed(shift);
    };
    // Set back an hour during a simulated sleep: five minutes awake, then ten asleep.
    bench.grant(&["set-back"], 900, false, cx);
    let back = bench.desk.access.grants()[0].id;
    bench.advance(300);
    set_wall(&mut bench, back, 3_600);
    bench.advance(599);
    assert_eq!(granted(covered(&bench.run(2, &["set-back"], cx))), 2);
    bench.advance(1);
    let late = bench.run(2, &["set-back"], cx);
    assert!(bench.prompts(&late, cx), "refused after 15 minutes of elapsed time");
    assert_eq!(bench.ended(), ["lifetime"], "recorded as expired");

    // Set forward a day: the shown end has passed, and the grant is still inside its lifetime.
    bench.grant(&["set-forward"], 900, false, cx);
    let forward = bench.desk.access.grants()[0].id;
    set_wall(&mut bench, forward, -86_400);
    bench.advance(60);
    assert_eq!(granted(covered(&bench.run(2, &["set-forward"], cx))), 2);
    assert_eq!(bench.desk.access.grants().len(), 1);
    assert_eq!(bench.ended(), ["lifetime"]);
}

/// A grant clock the test can fail: `u64::MAX` milliseconds is a failed read.
fn failing_clock(bench: &mut Bench) -> Arc<AtomicU64> {
    let millis = Arc::new(AtomicU64::new(1_000_000));
    let source = millis.clone();
    bench.desk.access.grant_clock = grants::Continuous::new(Box::new(move || {
        let now = source.load(Ordering::Acquire);
        (now != u64::MAX).then(|| Duration::from_millis(now))
    }));
    millis
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// A failed read ends each grant it was asked about, recorded as expired,
/// and the desktop is told. No grant starts without a reading, and a reading that goes back
/// counts as failed.
#[gpui::test]
fn a_clock_that_cannot_be_read_ends_each_grant_it_was_asked_about(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let clock = failing_clock(&mut bench);
    bench.grant(&["one"], 900, false, cx);
    bench.grant(&["two"], 900, true, cx);
    clock.store(u64::MAX, Ordering::Release);
    // A request under the first grant ends that grant only, and asks again.
    let sent = bench.run(2, &["one"], cx);
    assert!(bench.prompts(&sent, cx));
    assert_eq!(bench.desk.access.grants().len(), 1);
    assert_eq!(bench.ended(), ["lifetime"]);
    assert_eq!(bench.desk.access.take_notice(), Some(CLOCK_FAILED));
    // The broker's regular look ends the rest and wipes the holder.
    assert!(bench.desk.tick(Instant::now(), cx));
    assert!(bench.desk.access.grants().is_empty());
    assert!(bench.desk.access.held_value_digests().is_empty());
    assert_eq!(bench.ended(), ["lifetime", "lifetime"]);
    assert_eq!(bench.desk.access.take_notice(), Some(CLOCK_FAILED));
    // Without a reading the approval fails and creates nothing.
    bench.attach();
    let sent = bench.run(1, &["three"], cx);
    assert!(bench.approve(900, true, cx).is_err());
    assert!(matches!(sent.reply(), Answer::Failure(Code::Unavailable)));
    assert!(bench.desk.access.grants().is_empty() && bench.desk.access.held_value_digests().is_empty());
    // A reading earlier than the last one is a failed read.
    clock.store(2_000_000, Ordering::Release);
    bench.attach();
    bench.grant(&["four"], 900, true, cx);
    clock.store(1_999_000, Ordering::Release);
    bench.desk.tick(Instant::now() + GRANT_RECHECK, cx);
    assert!(bench.desk.access.grants().is_empty());
    assert_eq!(bench.ended().last().map(String::as_str), Some("lifetime"));
}

/// Run one command on the open vault, as the desktop's own controls do.
fn execute(bench: &Bench, command: Command, cx: &mut TestAppContext) -> oxidevault_core::Outcome {
    bench
        .desk
        .session
        .update(cx, |s, cx| s.execute(command, cx).expect("vault command"))
}

fn new_group(
    bench: &Bench,
    parent: oxidevault_core::GroupId,
    name: &str,
    cx: &mut TestAppContext,
) -> oxidevault_core::GroupId {
    match execute(
        bench,
        Command::CreateGroup {
            parent,
            name: name.into(),
        },
        cx,
    ) {
        oxidevault_core::Outcome::GroupCreated(id) => id,
        _ => panic!("group created"),
    }
}

fn exists(bench: &Bench, id: EntryId, cx: &mut TestAppContext) -> bool {
    bench
        .desk
        .session
        .update(cx, |s, cx| s.execute(Command::Entry(id), cx).is_ok())
}

fn root_group(bench: &Bench, cx: &mut TestAppContext) -> oxidevault_core::GroupId {
    bench
        .desk
        .session
        .read_with(cx, |s, _| s.tree.as_ref().expect("tree").id)
}

/// Stored in a field no binding reads. It must not reach the journal or history.
const UNBOUND_MARKER: &str = "synthetic-unbound-marker-64";

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// Every change to a covered entry ends its grant before the next request is answered,
/// with no save, tick or vault action in between, and the end is recorded. A request made
/// after the change asks again, or is refused when the entry is gone.
#[gpui::test]
fn any_change_to_a_covered_entry_ends_its_grant_before_the_next_answer(cx: &mut TestAppContext) {
    type Change = fn(&Bench, oxidevault_core::GroupId, &mut TestAppContext);
    // Each row: what changes, and whether the entry can still be bound afterwards.
    let changes: [(&str, bool, Change); 9] = [
        ("moved to another group", true, |bench, _, cx| {
            let to = new_group(bench, root_group(bench, cx), "Synthetic other", cx);
            let id = bench.desk.entries[0];
            execute(bench, Command::MoveEntry { id, to }, cx);
        }),
        ("its group moved", true, |bench, inner, cx| {
            let to = new_group(bench, root_group(bench, cx), "Synthetic outer", cx);
            execute(bench, Command::MoveGroup { id: inner, to }, cx);
        }),
        ("recycled", false, |bench, _, cx| {
            let id = bench.desk.entries[0];
            // The synthetic vault has its recycle bin turned off.
            bench.desk.session.update(cx, |s, cx| {
                let mut settings = s.settings().expect("settings");
                settings.recycle_bin_enabled = true;
                s.apply_settings(&settings, cx).expect("turn the recycle bin on");
            });
            execute(bench, Command::DeleteEntry(id), cx);
            assert!(exists(bench, id, cx), "the entry is in the recycle bin");
        }),
        ("deleted", false, |bench, _, cx| {
            let id = bench.desk.entries[0];
            // With the recycle bin off, as in the synthetic vault, a delete is permanent.
            execute(bench, Command::DeleteEntry(id), cx);
            assert!(!exists(bench, id, cx));
        }),
        ("an unbound field edited", true, |bench, _, cx| {
            bench.desk.edit(0, |edit| edit.notes = UNBOUND_MARKER.into(), cx);
        }),
        ("the user name edited", true, |bench, _, cx| {
            bench
                .desk
                .edit(0, |edit| edit.username = "synthetic-other-user".into(), cx);
        }),
        ("a tag added", true, |bench, _, cx| {
            bench.desk.edit(0, |edit| edit.tags.push("synthetic-tag".into()), cx);
        }),
        ("an attachment added", true, |bench, _, cx| {
            let id = bench.desk.entries[0];
            execute(
                bench,
                Command::AddAttachment {
                    id,
                    name: "synthetic.txt".into(),
                    data: b"synthetic attachment".to_vec(),
                },
                cx,
            );
        }),
        ("the bound field edited", true, |bench, _, cx| {
            bench.desk.edit(
                0,
                |edit| edit.password = "synthetic-changed-value-33".to_owned().into(),
                cx,
            );
        }),
    ];
    for (change, available, apply) in changes {
        for keep in [false, true] {
            let mut bench = Bench::new(cx);
            // The covered entry sits in a group of its own, placed before the approval.
            let inner = new_group(&bench, root_group(&bench, cx), "Synthetic inner", cx);
            let id = bench.desk.entries[0];
            execute(&bench, Command::MoveEntry { id, to: inner }, cx);
            bench.grant(&[ARGUMENT], 900, keep, cx);
            assert_eq!(granted(covered(&bench.run(2, &[ARGUMENT], cx))), 2, "{change}");
            apply(&bench, inner, cx);
            bench.attach();
            let sent = bench.run(2, &[ARGUMENT], cx);
            assert!(covered(&sent).is_none(), "{change} (kept: {keep}): nothing released");
            if available {
                assert!(bench.prompts(&sent, cx), "{change} (kept: {keep}): asks again");
            } else {
                assert_eq!(sent.code(), Some(Code::MissingBinding), "{change}");
            }
            assert!(bench.desk.access.grants().is_empty(), "{change} (kept: {keep})");
            assert!(bench.desk.access.held_value_digests().is_empty(), "{change}");
            assert_eq!(bench.ended(), [grants::ENTRY_CHANGED.as_str()], "{change}");
            let journal = bench.desk.journal();
            assert!(
                !journal.contains(UNBOUND_MARKER),
                "{change}: a value reached the journal"
            );
            let rows = format!("{:?}", bench.desk.access.history_rows());
            assert!(!rows.contains(UNBOUND_MARKER), "{change}: a value reached history");
        }
    }
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// A change elsewhere in the vault, or a rename of the covered entry's group, which the
/// revision leaves out, keeps the grant.
#[gpui::test]
fn a_change_outside_the_covered_entries_keeps_the_grant(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let inner = new_group(&bench, root_group(&bench, cx), "Synthetic inner", cx);
    let id = bench.desk.entries[0];
    execute(&bench, Command::MoveEntry { id, to: inner }, cx);
    bench.grant(&[ARGUMENT], 900, true, cx);
    bench
        .desk
        .edit(1, |edit| edit.notes = "synthetic other notes".into(), cx);
    execute(
        &bench,
        Command::RenameGroup {
            id: inner,
            name: "Synthetic renamed".into(),
        },
        cx,
    );
    bench.desk.tick(Instant::now(), cx);
    bench.attach();
    assert_eq!(granted(covered(&bench.run(2, &[ARGUMENT], cx))), 2);
    assert!(bench.ended().is_empty());
}

/// Open the synthetic vault file again in a new session, as an unlock does.
fn reopen(bench: &Bench, cx: &mut TestAppContext) -> Entity<Session> {
    let path = bench.desk.temp.path().join("vault.kdbx");
    let service = VaultService::unlock(&path, Credentials::password("ov-fixture-password".to_owned().into()))
        .expect("unlock synthetic vault");
    cx.new(|cx| Session::new(service, cx))
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// A grant marked to keep working: while the vault is locked its entries cannot be read,
/// and that alone ends nothing. A reopen of the unchanged file keeps it. A reopen after the
/// file was changed elsewhere ends it before anything is served.
#[gpui::test]
fn a_held_grant_is_compared_with_the_reopened_vault_before_any_release(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.grant(&[ARGUMENT], 900, true, cx);
    let held = bench.desk.access.held_value_digests();
    bench.desk.access.vault_left(false).expect("lock");
    let start = Instant::now();
    for step in 1..=3 {
        bench.desk.access.tick(None, start + GRANT_RECHECK * step);
    }
    assert_eq!(
        bench.desk.access.held_grants(),
        1,
        "no revision while locked ends nothing"
    );
    bench.attach();
    assert_eq!(granted(covered(&bench.locked(2, bench.op(&[ARGUMENT])))), 2);
    let ack = bench.locked(2, Operation::LaunchAck { request: "r1".into() });
    assert!(matches!(ack.result, Ok(Some(ResultBody::Authenticated))));

    // The same file, read again: every revision compares equal.
    let unchanged = reopen(&bench, cx);
    let access = &mut bench.desk.access;
    unchanged.read_with(cx, |s, _| access.vault_opened(s));
    assert_eq!(bench.desk.access.held_grants(), 1);
    assert_eq!(bench.desk.access.held_value_digests(), held);
    assert!(bench.ended().is_empty());

    // Another program edits a field no binding reads and saves the file.
    let path = bench.desk.temp.path().join("vault.kdbx");
    let mut other = VaultService::unlock(&path, Credentials::password("ov-fixture-password".to_owned().into()))
        .expect("unlock synthetic vault");
    let entry = bench.desk.entries[0];
    let Ok(oxidevault_core::Outcome::Entry(detail)) = other.execute(Command::Entry(entry)) else {
        panic!("entry detail");
    };
    let mut edit = EntryEdit::from(&*detail);
    edit.username = "synthetic-edited-elsewhere".into();
    other.execute(Command::UpdateEntry { id: entry, edit }).expect("edit");
    other.execute(Command::Save).expect("save");
    let changed = reopen(&bench, cx);
    let access = &mut bench.desk.access;
    changed.read_with(cx, |s, _| access.vault_opened(s));
    assert_eq!(bench.desk.access.held_grants(), 0);
    assert!(bench.desk.access.held_value_digests().is_empty());
    assert_eq!(bench.ended(), [grants::ENTRY_CHANGED.as_str()]);
    bench.attach();
    let op = bench.op(&[ARGUMENT]);
    assert!(
        covered(&bench.locked(2, op)).is_none(),
        "nothing is served from the holder"
    );
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// Idle suspension leaves the vault open. A held grant is compared with it before a
/// request is served from the holder, and on the broker's regular look.
#[gpui::test]
fn a_held_grant_is_compared_with_the_vault_during_idle_suspension(cx: &mut TestAppContext) {
    for seen_at in ["request", "tick"] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, true, cx);
        bench.desk.access.suspend_idle();
        bench.attach();
        assert_eq!(granted(covered(&bench.run(2, &[ARGUMENT], cx))), 2, "unchanged: served");
        bench
            .desk
            .edit(0, |edit| edit.username = "synthetic-idle-edit".into(), cx);
        if seen_at == "tick" {
            bench.desk.tick(Instant::now(), cx);
            assert_eq!(bench.desk.access.held_grants(), 0, "{seen_at}");
            bench.attach();
        }
        let sent = bench.run(2, &[ARGUMENT], cx);
        assert_eq!(sent.code(), Some(Code::Suspended), "{seen_at}: nothing served");
        assert!(sent.replies.try_recv().is_err());
        assert!(bench.desk.access.held_value_digests().is_empty(), "{seen_at}");
        assert_eq!(bench.ended(), [grants::ENTRY_CHANGED.as_str()], "{seen_at}");
    }
}

/// Start a real save of the session and leave it running: the vault service is out of the
/// session until `cx.run_until_parked()` lets the save finish.
fn begin_save(bench: &Bench, cx: &mut TestAppContext) {
    bench.desk.session.update(cx, Session::save);
    let busy = bench
        .desk
        .session
        .read_with(cx, |s, _| s.is_busy() && s.access_service().is_none());
    assert!(busy, "the save holds the vault service");
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// A save during idle suspension is an internal pause, not a change.
/// The desktop does not freeze the broker for it, because it is already suspended, so the
/// vault is out of the session while the broker looks. No grant ends for that. Nothing is
/// released under a grant until a comparison has been made, and an entry changed before or
/// during the save ends its grant at the first look after it, before any value leaves.
#[gpui::test]
fn a_save_during_idle_suspension_ends_no_grant_and_releases_nothing_until_compared(cx: &mut TestAppContext) {
    for changed in [false, true] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, true, cx);
        let held = bench.desk.access.held_value_digests();
        let start = Instant::now();
        bench.desk.tick(start, cx);
        assert_eq!(bench.desk.access.held_grants(), 1, "compared once with the open vault");
        bench.desk.access.suspend_idle();
        bench.attach();
        // The bound entry is edited just before the save, or an unrelated one is.
        if changed {
            bench
                .desk
                .edit(0, |edit| edit.username = "synthetic-edit-before-save".into(), cx);
        } else {
            bench
                .desk
                .edit(1, |edit| edit.title = "Synthetic renamed entry".into(), cx);
        }
        begin_save(&bench, cx);
        let journal = bench.desk.journal();

        // Every look during the save, at any time, leaves the grant and its holder alone.
        for step in 1..=3 {
            let access = &mut bench.desk.access;
            bench
                .desk
                .session
                .read_with(cx, |s, _| access.tick(Some(s), start + GRANT_RECHECK * step));
            assert_eq!(bench.desk.access.held_grants(), 1, "changed: {changed}, look {step}");
            assert_eq!(bench.desk.access.held_value_digests(), held);
            assert!(bench.ended().is_empty(), "changed: {changed}: ended during the pause");
        }
        // A request meanwhile is not served and is not recorded: nothing was compared. The
        // edit dropped the connections, as an edit does, so the client signs in again.
        bench.attach();
        let sent = bench.run(2, &[ARGUMENT], cx);
        assert_eq!(sent.code(), Some(Code::Suspended), "changed: {changed}");
        assert!(sent.replies.try_recv().is_err(), "nothing was released");
        assert_eq!(bench.run(2, &["other-argument"], cx).code(), Some(Code::Suspended));
        assert_eq!(bench.desk.journal(), journal, "changed: {changed}: nothing recorded");
        assert_eq!(bench.desk.access.held_grants(), 1);

        cx.run_until_parked();
        let done = bench
            .desk
            .session
            .read_with(cx, |s, _| !s.is_busy() && s.access_service().is_some());
        assert!(done, "the save finished");

        // The next request compares first. An unchanged grant is served, a changed one is not.
        let sent = bench.run(2, &[ARGUMENT], cx);
        if changed {
            assert_eq!(sent.code(), Some(Code::Suspended), "the changed entry is not served");
            assert!(sent.replies.try_recv().is_err());
            assert!(bench.desk.access.held_value_digests().is_empty());
            assert_eq!(bench.ended(), [grants::ENTRY_CHANGED.as_str()]);
        } else {
            assert_eq!(granted(covered(&sent)), 2, "unchanged: served after the comparison");
            assert_eq!(sample(&sent), bench.value(0, cx));
            assert_eq!(bench.desk.access.held_value_digests(), held);
            assert!(bench.ended().is_empty());
        }
    }
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// A look skipped for a save does not count as a comparison. With nothing
/// else changed, the first look after the save still compares and finds what moved during it.
#[gpui::test]
fn a_look_skipped_during_a_save_is_not_recorded_as_a_comparison(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.grant(&[ARGUMENT], 900, true, cx);
    let start = Instant::now();
    bench.desk.tick(start, cx);
    bench.desk.access.suspend_idle();
    bench
        .desk
        .edit(1, |edit| edit.title = "Synthetic renamed entry".into(), cx);
    begin_save(&bench, cx);
    let access = &mut bench.desk.access;
    bench.desk.session.read_with(cx, |s, _| access.tick(Some(s), start));
    assert_eq!(bench.desk.access.held_grants(), 1);
    // The bound value cannot be compared with what the grant holds after this.
    let id = bench.desk.access.grants()[0].id;
    bench.desk.access.grants.get_mut(id).expect("grant").terms.marks.clear();
    cx.run_until_parked();
    // Well inside the recheck interval of the look that was skipped.
    bench.desk.tick(start, cx);
    assert_eq!(bench.desk.access.held_grants(), 0);
    assert!(bench.desk.access.held_value_digests().is_empty());
    assert_eq!(bench.ended(), ["binding_changed"]);
}

/// What a request must leave unchanged when it is refused: every stored byte, the card queue,
/// the tickets, the grants and the receipts.
fn untouched(bench: &mut Bench) -> (Vec<Vec<u8>>, Vec<HistoryOperation>, usize, usize, usize, usize, usize) {
    let now = Instant::now();
    let access = &bench.desk.access;
    (
        files(&bench.desk.temp.path().join("profile")),
        operations(access),
        access.waiting.len() + access.waiting_requests(now).len(),
        access.tickets.len() + access.receipts.len(),
        access.queue.live(now).count(),
        access.grants.matching(|_| true).len(),
        access.pending_approvals(now),
    )
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// Unsupported requests and single-field fills while locked or
/// idle-suspended are refused with no side effect: no card, ticket, notification,
/// grant or history row, and not one byte written. The code says why, in each state of the
/// vault. `describe` and `doctor_probe` are answered, with no side effect either. An
/// unauthenticated peer learns the version and the build, and nothing about the vault.
#[gpui::test]
fn unsupported_requests_and_unavailable_fills_have_no_side_effect(cx: &mut TestAppContext) {
    let project = |bench: &Bench| bench.desk.project.to_str().expect("test path").to_owned();
    // The code each state answers with: the vault is open, locked, or idle-suspended.
    for (state, code) in [
        ("unlocked", Code::WrongCapability),
        ("locked", Code::Locked),
        ("idle", Code::Suspended),
    ] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, true, cx);
        let browser = bench.desk.client(5, Role::Browser, "Browser");
        match state {
            "locked" => bench.desk.access.vault_left(false).expect("lock"),
            "idle" => bench.desk.access.suspend_idle(),
            _ => {}
        }
        bench.attach();
        bench.desk.attach(5, &browser, Role::Browser);
        let folder = project(&bench);
        let probe = || Operation::DoctorProbe {
            project: Some(folder.clone()),
            environment: None,
        };
        let terminal = [
            (
                "describe",
                Operation::Describe {
                    project: folder.clone(),
                    environment: None,
                },
            ),
            ("doctor_probe", probe()),
            (
                "doctor_probe without a project",
                Operation::DoctorProbe {
                    project: None,
                    environment: None,
                },
            ),
            (
                "scan_exact",
                Operation::ScanExact {
                    project: folder.clone(),
                    environment: None,
                    paths: vec!["synthetic.txt".into()],
                },
            ),
            ("worktree_offer", Operation::WorktreeOffer { folder: folder.clone() }),
            (
                "git_credential",
                Operation::GitCredential {
                    host: "git.example.com".into(),
                    path: Some("synthetic/repository.git".into()),
                },
            ),
        ];
        let fill = |fields| Operation::PrepareFill {
            tab_id: 1,
            document_id: "d1".into(),
            origin: "https://login.example.com".into(),
            action: "https://login.example.com/login".into(),
            nonce: "n1".into(),
            fields,
        };
        let mut sends = vec![];
        for (name, op) in terminal {
            // The unlocked terminal now gets its own one-time comparison card.
            if state == "unlocked" && matches!(op, Operation::ScanExact { .. }) {
                continue;
            }
            sends.push((format!("{name} ({state})"), 2, op));
        }
        // Unlocked single-field approvals are covered through the desktop in broker_negative.
        if state != "unlocked" {
            sends.push((
                format!("fill of the user name ({state})"),
                5,
                fill(FillFields::Username),
            ));
            sends.push((format!("fill of the password ({state})"), 5, fill(FillFields::Password)));
        }
        // A peer that never authenticated is not paired. The probe is the one request it may
        // send, and it learns nothing from a refusal.
        sends.push((format!("doctor_probe, unauthenticated ({state})"), 9, probe()));

        let before = untouched(&mut bench);
        for (name, connection, op) in sends {
            let sent = if state == "locked" {
                bench.locked(connection, op)
            } else {
                bench.desk.send(connection, op, cx)
            };
            // The probe answers in every state but an idle one, and an unpaired peer in each.
            // `describe` answers with the vault open. An answer changes as little as a refusal.
            let answered = connection == 9
                || (name.starts_with("doctor_probe") && state != "idle")
                || (name.starts_with("describe") && state == "unlocked");
            assert_eq!(sent.code(), (!answered).then_some(code), "{name}");
            if connection == 9 {
                let Ok(Some(ResultBody::Probe {
                    paired: false,
                    vault: None,
                    project: None,
                    ..
                })) = sent.result
                else {
                    panic!("{name}: an unpaired peer learned more than the version and the build");
                };
            }
            assert!(sent.replies.try_recv().is_err(), "{name}: nothing was dispatched");
            assert!(
                bench.desk.access.pending(Instant::now()).is_none(),
                "{name}: a card appeared"
            );
            assert!(untouched(&mut bench) == before, "{name}: the request changed something");
        }
        assert_eq!(bench.desk.access.held_grants(), 1, "{state}: the grant is untouched");
        assert!(bench.ended().is_empty(), "{state}");
    }
}

// @see docs/specs/310-project-bindings/spec.md [FR-5]
// @see docs/specs/310-project-bindings/design.md [DES-RUN]
/// The bound folder is replaced by a symbolic link after the approval. The link leads
/// to a folder that holds the same template, so only the folder's identity tells them apart.
/// Nothing is served under the grant, with the vault open or locked, and the grant ends at
/// the next look with the reason it is recorded for a changed project input.
#[gpui::test]
fn a_bound_folder_replaced_by_a_symbolic_link_is_not_served_under_the_grant(cx: &mut TestAppContext) {
    // `keep`: the grant is marked to keep working. `lock`: the vault is locked at the request.
    for (keep, lock) in [(false, false), (true, false), (true, true)] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, keep, cx);
        bench.settle(1, cx);
        let held = bench.desk.access.held_value_digests();
        let intents = bench.desk.intents(HistoryOperation::Run);
        // The same template in another folder, and the bound path made a link to it.
        let project = bench.desk.project.clone();
        let other = bench.desk.temp.path().canonicalize().expect("temp").join("other");
        fs::create_dir(&other).expect("other folder");
        fs::copy(project.join(".env.oxidevault"), other.join(".env.oxidevault")).expect("same template");
        fs::remove_dir_all(&project).expect("remove bound folder");
        std::os::unix::fs::symlink(&other, &project).expect("link");
        if lock {
            bench.desk.access.vault_left(false).expect("lock");
        }
        bench.attach();

        let op = bench.op(&[ARGUMENT]);
        let sent = if lock {
            bench.locked(2, op)
        } else {
            bench.desk.send(2, op, cx)
        };
        assert!(
            covered(&sent).is_none(),
            "keep: {keep}, lock: {lock}: served under the grant"
        );
        assert!(sent.replies.try_recv().is_err(), "nothing was released");
        assert_eq!(
            bench.desk.intents(HistoryOperation::Run),
            intents,
            "no use was recorded"
        );
        assert_eq!(
            bench.desk.access.held_value_digests(),
            held,
            "the request ended nothing"
        );
        assert_eq!(bench.uses(), [1], "the grant counted no use");

        // At the next look the grant ends, recorded as a change of the project's inputs.
        let access = &mut bench.desk.access;
        let now = Instant::now() + GRANT_RECHECK;
        if lock {
            access.tick(None, now);
        } else {
            bench.desk.session.read_with(cx, |s, _| access.tick(Some(s), now));
        }
        assert!(
            bench.desk.access.held_value_digests().is_empty(),
            "keep: {keep}, lock: {lock}"
        );
        assert_eq!(bench.ended(), ["template_changed"], "keep: {keep}, lock: {lock}");
    }
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// A request under a grant marked to keep working arrives while the
/// vault is locked. One millisecond before the end it is served, and the grant is untouched.
/// At the end itself it is refused, nothing is released or counted, and the request itself ends
/// the grant, recorded as expired, with no tick in between.
#[gpui::test]
fn a_request_at_the_exact_end_of_a_grant_while_locked_is_refused_and_ends_it(cx: &mut TestAppContext) {
    // The grant starts at the clock's 1 000 ms and lasts 900 s.
    let end = 1_000 + 900_000;
    for (instant, served) in [(end - 1, true), (end, false), (end + 1, false)] {
        let mut bench = Bench::new(cx);
        let held = bench.value(0, cx);
        bench.grant(&[ARGUMENT], 900, true, cx);
        bench.desk.access.vault_left(false).expect("lock");
        bench.attach();
        bench.clock.store(instant, Ordering::Release);
        let intents = bench.desk.intents(HistoryOperation::Run);
        let op = bench.op(&[ARGUMENT]);
        let sent = bench.locked(2, op);
        if served {
            assert_eq!(granted(covered(&sent)), 2, "{instant} ms: one unit before the end");
            assert_eq!(sample(&sent), held);
            assert!(bench.ended().is_empty());
            assert_eq!(bench.desk.access.held_grants(), 1);
        } else {
            assert_eq!(sent.code(), Some(Code::Locked), "{instant} ms: the end is refused");
            assert!(sent.replies.try_recv().is_err());
            assert_eq!(
                bench.desk.intents(HistoryOperation::Run),
                intents,
                "no use was recorded"
            );
            assert_eq!(bench.uses(), [1], "no use was counted");
            assert_eq!(bench.ended(), ["lifetime"], "ended by the request, as expired");
            assert!(bench.desk.access.held_value_digests().is_empty(), "the holder is wiped");
            assert_eq!(bench.desk.access.held_grants(), 0);
        }
    }
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// The use cap is enforced by real requests, with the counter never set by
/// the test: a grant of 15 minutes allows 100 uses, the approved one included. Each is served
/// and counted, the last one ends the grant, and the next request is refused. Unlocked the
/// request asks again. Locked it is answered `locked` and releases nothing.
#[gpui::test]
fn the_use_cap_is_enforced_by_real_requests_unlocked_and_locked(cx: &mut TestAppContext) {
    for lock in [false, true] {
        let mut bench = Bench::new(cx);
        let release = bench.grant(&[ARGUMENT], 900, lock, cx);
        assert!(matches!(
            release,
            Release::Granted {
                used: 1,
                use_limit: 100,
                ..
            }
        ));
        if lock {
            bench.desk.access.vault_left(false).expect("lock");
        }
        bench.attach();
        for used in 2..=100 {
            let sent = if lock {
                // The client acknowledges each release before it asks again.
                if used > 2 {
                    let ack = bench.locked(2, Operation::LaunchAck { request: "r1".into() });
                    assert!(matches!(ack.result, Ok(Some(ResultBody::Authenticated))), "use {used}");
                }
                let op = bench.op(&[ARGUMENT]);
                bench.locked(2, op)
            } else {
                bench.run(2, &[ARGUMENT], cx)
            };
            assert_eq!(granted(covered(&sent)), used, "lock: {lock}: use {used} is served");
        }
        assert_eq!(
            bench.uses(),
            (1..=100).collect::<Vec<_>>(),
            "every use was recorded once"
        );
        assert_eq!(bench.ended(), ["use_count"], "the last use ends the grant");
        assert!(bench.desk.access.held_value_digests().is_empty(), "the holder is wiped");
        // The 101st request. The last release is acknowledged first, as the client does.
        if lock {
            let ack = bench.locked(2, Operation::LaunchAck { request: "r1".into() });
            assert!(matches!(ack.result, Ok(Some(ResultBody::Authenticated))));
            let intents = bench.desk.intents(HistoryOperation::Run);
            let op = bench.op(&[ARGUMENT]);
            let sent = bench.locked(2, op);
            assert_eq!(sent.code(), Some(Code::Locked), "locked: the next use is refused");
            assert!(sent.replies.try_recv().is_err());
            assert_eq!(bench.desk.intents(HistoryOperation::Run), intents, "no 101st use");
        } else {
            let sent = bench.run(2, &[ARGUMENT], cx);
            assert!(covered(&sent).is_none(), "unlocked: not served under the grant");
            assert!(bench.prompts(&sent, cx), "unlocked: the request asks again");
        }
        assert_eq!(bench.uses().len(), 100, "lock: {lock}: no 101st use was counted");
        assert!(bench.desk.access.grants().is_empty());
    }
}

// @see docs/specs/310-project-bindings/spec.md [FR-5]
// @see docs/specs/310-project-bindings/design.md [DES-RUN]
/// The project is the canonical directory. A symbolic link to the bound folder is the
/// same project: the request is served under the grant as one use, and what the desktop
/// records names the real folder and never the link.
#[gpui::test]
fn an_alias_of_the_same_directory_is_the_same_project(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.grant(&[ARGUMENT], 900, false, cx);
    bench.settle(1, cx);
    let link = bench.desk.temp.path().canonicalize().expect("temp").join("alias");
    std::os::unix::fs::symlink(&bench.desk.project, &link).expect("link");
    let op = run_op(&link, None, &bench.tool, &[ARGUMENT]);
    let sent = bench.desk.send(2, op, cx);
    assert_eq!(granted(covered(&sent)), 2, "served under the grant, as one use");
    assert!(bench.desk.access.pending(Instant::now()).is_none(), "no card");
    assert_eq!(bench.uses(), [1, 2]);
    let ack = bench.desk.send(2, Operation::LaunchAck { request: "r1".into() }, cx);
    assert!(matches!(ack.result, Ok(Some(ResultBody::Authenticated))));
    let rows = bench.desk.access.history_rows();
    let runs: Vec<_> = rows
        .iter()
        .filter(|row| row.operation == HistoryOperation::Run)
        .collect();
    assert_eq!(runs.len(), 2);
    for row in runs {
        assert_eq!(row.project.as_ref(), Some(&bench.desk.project), "the canonical folder");
        assert!(!row.scope.contains("alias"), "the link is not shown");
    }
    assert_eq!(runs_outcome(&rows), Some(HistoryOutcome::Delivered));
    let needle = link.to_str().expect("test path").as_bytes();
    for bytes in files(&bench.desk.temp.path().join("profile")) {
        assert!(!contains(&bytes, needle), "the link's path reached a file");
    }
}

fn runs_outcome(rows: &[HistoryRow]) -> Option<HistoryOutcome> {
    rows.iter()
        .find(|row| row.operation == HistoryOperation::Run && row.receipt.is_some())
        .map(|row| row.outcome)
}

// @see docs/specs/310-project-bindings/spec.md [FR-5]
// @see docs/specs/310-project-bindings/design.md [DES-RUN]
/// A link to a different directory that holds a byte-identical template is another
/// project. The same command is not served under the grant, nothing is released or counted,
/// and the folder, which is not registered, is refused.
#[gpui::test]
fn a_look_alike_directory_behind_a_link_is_not_the_bound_project(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.grant(&[ARGUMENT], 900, false, cx);
    bench.settle(1, cx);
    let root = bench.desk.temp.path().canonicalize().expect("temp");
    let other = root.join("look-alike");
    fs::create_dir(&other).expect("other folder");
    fs::copy(
        bench.desk.project.join(".env.oxidevault"),
        other.join(".env.oxidevault"),
    )
    .expect("same template");
    let link = root.join("alias");
    std::os::unix::fs::symlink(&other, &link).expect("link");
    let journal = bench.desk.journal();
    let op = run_op(&link, None, &bench.tool, &[ARGUMENT]);
    let sent = bench.desk.send(2, op, cx);
    assert_eq!(sent.code(), Some(Code::MissingBinding), "the folder is not registered");
    assert!(covered(&sent).is_none(), "not served under the grant");
    assert!(sent.replies.try_recv().is_err(), "nothing was released");
    assert_eq!(bench.uses(), [1], "no use was counted");
    assert_eq!(bench.desk.journal(), journal, "nothing was recorded");
    assert!(bench.desk.access.pending(Instant::now()).is_none(), "no card");
    assert_eq!(bench.desk.access.grants().len(), 1, "the grant is untouched");
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// An entry change ends the grant even when its end cannot be recorded.
#[gpui::test]
fn an_entry_change_ends_the_grant_when_history_cannot_record_the_end(cx: &mut TestAppContext) {
    for keep in [false, true] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, keep, cx);
        let store = bench.desk.access.store.as_mut().expect("store");
        store.interrupt = Some(store::WriteStage::Appended);
        store.interrupt_after = 0;
        bench
            .desk
            .edit(0, |edit| edit.username = "synthetic-other-user".into(), cx);
        bench.desk.tick(Instant::now(), cx);
        assert!(bench.desk.access.grants().is_empty(), "kept: {keep}");
        assert!(bench.desk.access.held_value_digests().is_empty());
        assert!(bench.ended().is_empty(), "the end could not be recorded");
        bench.desk.client_refused();
    }
}

/// Replace the console owner with one the test sets. `None` is an owner that cannot be read.
fn console(bench: &mut Bench) -> Arc<std::sync::Mutex<Option<u32>>> {
    let owner = Arc::new(std::sync::Mutex::new(Some(nix::unistd::geteuid().as_raw())));
    let source = owner.clone();
    bench.desk.access.console_owner = Box::new(move || *source.lock().expect("owner"));
    owner
}

// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// On the recheck, a console owned by another user, or one whose owner cannot be read,
/// ends every grant with `logout`, closes the endpoint and tells the desktop. Switching back
/// opens nothing: only **Turn on** does.
#[gpui::test]
fn a_user_switch_ends_every_grant_and_local_access_stays_off(cx: &mut TestAppContext) {
    let own = nix::unistd::geteuid().as_raw();
    for switched in [Some(own.wrapping_add(1)), None] {
        let mut bench = Bench::new(cx);
        let owner = console(&mut bench);
        bench.grant(&["plain"], 900, false, cx);
        bench.grant(&["kept"], 900, true, cx);
        // The same owner: nothing changes.
        let start = Instant::now();
        bench.desk.tick(start, cx);
        assert!(bench.desk.access.enabled() && bench.desk.access.grants().len() == 2);
        // Another owner is seen on the next recheck, not before.
        *owner.lock().expect("owner") = switched;
        bench.desk.tick(start + GRANT_RECHECK - Duration::from_millis(1), cx);
        assert!(
            bench.desk.access.enabled(),
            "{switched:?}: checked on the recheck interval"
        );
        assert!(bench.desk.tick(start + GRANT_RECHECK, cx));
        assert!(!bench.desk.access.enabled() && bench.desk.access.server.is_none());
        assert!(bench.desk.access.grants().is_empty());
        assert!(bench.desk.access.held_value_digests().is_empty());
        assert_eq!(bench.ended(), ["logout", "logout"], "{switched:?}");
        assert_eq!(bench.desk.access.take_notice(), Some(USER_SWITCHED));
        // Switching back opens nothing by itself.
        *owner.lock().expect("owner") = Some(own);
        for step in 2..=4 {
            bench.desk.tick(start + GRANT_RECHECK * step, cx);
        }
        assert!(!bench.desk.access.enabled() && bench.desk.access.server.is_none());
        assert!(bench.desk.access.take_notice().is_none());
        // The person turns it on again in the window, and the same request asks.
        bench.enable(cx);
        bench.attach();
        let sent = bench.run(2, &["plain"], cx);
        assert!(bench.prompts(&sent, cx));
    }
    // While the vault is locked a held grant ends the same way.
    let mut bench = Bench::new(cx);
    let owner = console(&mut bench);
    bench.grant(&[ARGUMENT], 900, true, cx);
    bench.desk.access.vault_left(false).expect("lock");
    assert!(bench.desk.access.serving_locked());
    *owner.lock().expect("owner") = Some(own.wrapping_add(1));
    bench.desk.access.tick(None, Instant::now());
    assert!(!bench.desk.access.serving_locked() && bench.desk.access.server.is_none());
    assert!(bench.desk.access.held_value_digests().is_empty());
    assert_eq!(bench.ended(), ["logout"]);
}

#[test]
fn the_console_owner_can_be_read() {
    // A session on this machine has a console device. Its owner is whoever has the console
    // now, which need not be this user.
    assert!(console_owner().is_some());
}

/// Compare every approval with the open vault now, as the desktop does after a change it made.
fn compare_now(bench: &mut Bench, cx: &mut TestAppContext) -> bool {
    let access = &mut bench.desk.access;
    bench
        .desk
        .session
        .read_with(cx, |s, _| access.compare_after_change(s, Instant::now()))
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// After an edit or a delete the app made, an approval whose entry changed ends at
/// once, with no tick and no request, and the notice names the project and the reason and
/// holds no value.
#[gpui::test]
fn a_change_the_app_made_ends_the_covering_approval_at_once_and_says_why(cx: &mut TestAppContext) {
    for keep in [false, true] {
        for delete in [false, true] {
            let mut bench = Bench::new(cx);
            bench.grant(&[ARGUMENT], 900, keep, cx);
            assert_eq!(bench.desk.access.grants().len(), 1);
            let project = bench.desk.project.display().to_string();
            if delete {
                let id = bench.desk.entries[0];
                bench.desk.session.update(cx, |s, cx| {
                    s.execute(Command::DeleteEntry(id), cx)
                        .expect("delete the covered entry");
                });
            } else {
                bench.desk.edit(
                    0,
                    |edit| edit.password = "synthetic-changed-value-33".to_owned().into(),
                    cx,
                );
            }
            assert!(compare_now(&mut bench, cx), "kept {keep}, delete {delete}");
            assert!(bench.desk.access.grants().is_empty(), "gone at once");
            assert_eq!(bench.ended(), [grants::ENTRY_CHANGED.as_str()]);
            let notice = bench.desk.access.take_ended_notice().expect("a notice");
            assert!(notice.contains(&project) && notice.contains("changed"), "{notice}");
            for value in ["synthetic-changed-value-33", ARGUMENT] {
                assert!(!notice.contains(value), "no value in the notice");
            }
            assert!(bench.desk.access.take_ended_notice().is_none(), "read once");
        }
    }
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// A change to another entry ends nothing and says nothing, and the approval still
/// covers the next request.
#[gpui::test]
fn a_change_to_an_entry_no_approval_covers_keeps_the_approval_and_makes_no_notice(cx: &mut TestAppContext) {
    for keep in [false, true] {
        let mut bench = Bench::new(cx);
        bench.grant(&[ARGUMENT], 900, keep, cx);
        bench
            .desk
            .edit(1, |edit| edit.title = "Synthetic renamed entry".into(), cx);
        assert!(!compare_now(&mut bench, cx), "kept {keep}");
        assert_eq!(bench.desk.access.grants().len(), 1);
        assert!(bench.ended().is_empty());
        assert!(bench.desk.access.take_ended_notice().is_none());
        bench.attach();
        let sent = bench.run(2, &[ARGUMENT], cx);
        assert_eq!(granted(covered(&sent)), 2, "still covered with no prompt");
    }
}

#[gpui::test]
fn overview_only_reports_this_terminal_and_never_discloses_a_grant_command(cx: &mut TestAppContext) {
    let mut b = Bench::new(cx);
    b.desk.client(3, Role::Terminal, "different");
    b.desk.client(4, Role::Browser, "browser");
    let pending = b.run(1, &[ARGUMENT], cx);
    let read =
        |b: &mut Bench, conn, cx: &mut TestAppContext| b.desk.send(conn, Operation::ClientOverview {}, cx).result;
    assert!(matches!(read(&mut b, 4, cx), Err(Refusal::Code(Code::WrongCapability))));
    let Ok(Some(ResultBody::Overview {
        waiting: Some(wait), ..
    })) = read(&mut b, 2, cx)
    else {
        panic!("missing pending request")
    };
    assert_eq!(wait.argv, Some(vec![ARGUMENT.to_owned()]));
    assert!(matches!(
        read(&mut b, 3, cx),
        Ok(Some(ResultBody::Overview { waiting: None, .. }))
    ));
    assert!(matches!(read(&mut b, 1, cx), Err(Refusal::Code(Code::Busy))));
    for last in b.desk.access.last_overview.values_mut() {
        *last -= Duration::from_secs(1);
    }
    b.approve(900, true, cx).expect("approve via desktop");
    assert!(matches!(pending.reply(), Answer::Success(ResultBody::Released { .. })));
    b.settle(1, cx);
    let Ok(Some(ResultBody::Overview {
        waiting: None,
        approvals,
        projects,
        recent,
        ..
    })) = read(&mut b, 2, cx)
    else {
        panic!("overview")
    };
    assert_eq!((approvals.len(), projects.len(), recent.len()), (1, 1, 1));
    let encoded = serde_json::to_string(&(approvals, recent)).unwrap();
    for forbidden in [ARGUMENT, "program", "argv", "entry", "grant_id", "binding_id"] {
        assert!(!encoded.contains(forbidden));
    }
    let Ok(Some(ResultBody::Overview {
        approvals,
        projects,
        recent,
        ..
    })) = read(&mut b, 3, cx)
    else {
        panic!("second enrollment")
    };
    assert!(approvals.is_empty() && projects.is_empty() && recent.is_empty());
    b.desk.access.suspend_idle();
    b.attach();
    assert!(matches!(
        read(&mut b, 2, cx),
        Err(Refusal::Code(Code::Suspended | Code::Locked))
    ));
    b.desk.access.vault_left(false).expect("lock");
    b.attach();
    assert!(matches!(
        b.locked(2, Operation::ClientOverview {}).result,
        Err(Refusal::Code(Code::Locked))
    ));
}

#[gpui::test]
fn overview_does_not_sample_or_consume_grant_clock_failures(cx: &mut TestAppContext) {
    let mut b = Bench::new(cx);
    let clock = failing_clock(&mut b);
    b.grant(&["one"], 900, false, cx);
    clock.store(u64::MAX, Ordering::Release);
    assert!(matches!(
        b.desk.send(2, Operation::ClientOverview {}, cx).result,
        Ok(Some(ResultBody::Overview { .. }))
    ));
    assert!(b.desk.access.grant_clock.now().is_none());
}

/// A run of the bench's tool at a masking level.
fn at_level(bench: &Bench, level: Masking) -> Operation {
    let mut op = bench.op(&[ARGUMENT]);
    let Operation::Launch { masking, .. } = &mut op else {
        unreachable!("a launch")
    };
    *masking = level;
    op
}

fn send_at(bench: &mut Bench, connection: u64, level: Masking, cx: &mut TestAppContext) -> Sent {
    bench.settle(connection, cx);
    let op = at_level(bench, level);
    bench.desk.send(connection, op, cx)
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// What the approved row covers, by approved masking level.
fn covered_by(approved: Masking) -> &'static [Masking] {
    use Masking::{Captured, Full, Off, Stderr, Stdout, Terminal};
    match approved {
        Off => &[Off, Terminal, Stdout, Stderr, Captured, Full],
        Terminal => &[Terminal, Stdout, Stderr, Captured, Full],
        Stdout => &[Stdout, Captured, Full],
        Stderr => &[Stderr, Captured, Full],
        Captured => &[Captured, Full],
        Full => &[Full],
    }
}

/// Approve the bench's tool for a time at `level`, to keep working after the lock.
fn approve_at(bench: &mut Bench, connection: u64, level: Masking, cx: &mut TestAppContext) -> Sent {
    let sent = send_at(bench, connection, level, cx);
    assert!(matches!(sent.result, Ok(None)), "a level that is not covered asks");
    let card = bench.desk.access.pending(Instant::now()).expect("a card");
    assert_eq!(card.run.expect("a run").masking, level);
    bench.approve(900, true, cx).expect("allow for a time");
    sent
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// A timed approval never covers a run with less protection than the one approved,
/// with the vault open, while local access is idle, with the vault locked and right after an
/// unlock. All 36 pairs of levels.
#[gpui::test]
fn an_approval_covers_only_the_same_or_more_masking_in_every_vault_state(cx: &mut TestAppContext) {
    for approved in Masking::ALL {
        let mut bench = Bench::new(cx);
        approve_at(&mut bench, 1, approved, cx);
        assert_eq!(bench.desk.access.grants()[0].masking, approved);
        let covers = |asked: Masking| covered_by(approved).contains(&asked);

        for asked in Masking::ALL {
            let sent = send_at(&mut bench, 2, asked, cx);
            assert_eq!(covered(&sent).is_some(), covers(asked), "open {approved:?} {asked:?}");
            assert_eq!(bench.prompts(&sent, cx), !covers(asked), "open {approved:?} {asked:?}");
        }

        bench.desk.access.suspend_idle();
        bench.attach();
        for asked in Masking::ALL {
            let uses = bench.uses().len();
            let sent = send_at(&mut bench, 2, asked, cx);
            assert_eq!(covered(&sent).is_some(), covers(asked), "idle {approved:?} {asked:?}");
            if !covers(asked) {
                assert_eq!(sent.code(), Some(Code::Suspended));
                assert_eq!(bench.uses().len(), uses, "no use is counted");
            }
            assert!(bench.desk.access.pending(Instant::now()).is_none());
        }

        bench.settle(2, cx);
        bench.desk.access.vault_left(false).expect("lock");
        bench.attach();
        for asked in Masking::ALL {
            let uses = bench.uses().len();
            let op = at_level(&bench, asked);
            let sent = bench.locked(2, op);
            assert_eq!(covered(&sent).is_some(), covers(asked), "locked {approved:?} {asked:?}");
            if covers(asked) {
                bench.locked(2, Operation::LaunchAck { request: "r1".into() });
            } else {
                assert_eq!(sent.code(), Some(Code::Locked));
                assert_eq!(bench.uses().len(), uses, "no use is counted");
            }
            assert!(bench.desk.access.pending(Instant::now()).is_none() && bench.desk.access.waiting.is_empty());
        }

        // The vault is open again, but this desktop has not joined it to local access yet.
        for asked in Masking::ALL {
            if !covers(asked) {
                let op = at_level(&bench, asked);
                let sent = bench.desk.send(2, op, cx);
                assert_eq!(sent.code(), Some(Code::Locked), "before rejoin {approved:?} {asked:?}");
                assert!(bench.desk.access.pending(Instant::now()).is_none() && bench.desk.access.waiting.is_empty());
            }
        }

        // The request that was refused shows a card now, and nothing left before its answer.
        bench.enable(cx);
        bench.attach();
        for asked in Masking::ALL {
            let sent = send_at(&mut bench, 2, asked, cx);
            assert_eq!(covered(&sent).is_some(), covers(asked), "after {approved:?} {asked:?}");
            assert_eq!(bench.prompts(&sent, cx), !covers(asked), "after {approved:?} {asked:?}");
        }
    }
}

/// One command approved at two levels: a request is served from whichever covers it, also when
/// the first one that covers it cannot be used.
#[gpui::test]
fn two_approvals_of_one_command_each_serve_their_own_levels(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let sent = send_at(&mut bench, 1, Masking::Full, cx);
    assert!(matches!(sent.result, Ok(None)));
    bench.approve(900, false, cx).expect("not kept after the lock");
    approve_at(&mut bench, 1, Masking::Captured, cx);
    assert_eq!(bench.desk.access.grants().len(), 2);
    // The first approval ends at the lock. Before that, only the kept one can serve while idle.
    bench.desk.access.suspend_idle();
    bench.attach();
    assert!(covered(&send_at(&mut bench, 2, Masking::Full, cx)).is_some());
    assert_eq!(
        send_at(&mut bench, 2, Masking::Terminal, cx).code(),
        Some(Code::Suspended)
    );
}

fn use_of(sent: &Sent) -> Option<PairingUse> {
    match &sent.result {
        Ok(Some(ResultBody::Released { pairing_use, .. })) => Some(*pairing_use),
        _ => None,
    }
}

fn set_use(bench: &mut Bench, pair: &str, pairing_use: PairingUse) {
    bench
        .desk
        .access
        .set_client_use(pair, pairing_use, Instant::now())
        .expect("set the use");
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// An agent's pairing always masks. Its request for no masking is refused before any
/// approval is looked for and shows no card, and a locked desktop still says only `locked`.
#[gpui::test]
fn an_agents_request_for_no_masking_is_refused_with_no_card(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let pair = bench.pair.clone();
    set_use(&mut bench, &pair, PairingUse::Agent);
    assert_eq!(
        send_at(&mut bench, 1, Masking::Off, cx).code(),
        Some(Code::WrongCapability)
    );
    assert!(bench.desk.access.pending(Instant::now()).is_none());

    // Whatever else it states, the card and the approval say that everything is masked.
    let sent = send_at(&mut bench, 1, Masking::Terminal, cx);
    let run = bench
        .desk
        .access
        .pending(Instant::now())
        .expect("a card")
        .run
        .expect("a run");
    assert_eq!((run.masking, run.pairing_use), (Masking::Full, Some(PairingUse::Agent)));
    bench.approve(900, true, cx).expect("allow for a time");
    assert!(matches!(
        sent.reply(),
        Answer::Success(ResultBody::Released {
            pairing_use: PairingUse::Agent,
            ..
        })
    ));
    for level in Masking::ALL {
        let sent = send_at(&mut bench, 2, level, cx);
        if level == Masking::Off {
            assert_eq!(sent.code(), Some(Code::WrongCapability), "also under an approval");
        } else {
            assert_eq!(use_of(&sent), Some(PairingUse::Agent), "{level:?}");
        }
        assert!(bench.desk.access.pending(Instant::now()).is_none());
    }

    bench.settle(2, cx);
    bench.desk.access.vault_left(false).expect("lock");
    bench.attach();
    let off = at_level(&bench, Masking::Off);
    assert_eq!(bench.locked(2, off).code(), Some(Code::Locked));
    let captured = at_level(&bench, Masking::Captured);
    assert_eq!(use_of(&bench.locked(2, captured)), Some(PairingUse::Agent));
    assert!(bench.desk.access.waiting.is_empty());
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// The same command under another label asks again, whatever the use of either.
#[gpui::test]
fn an_approval_never_crosses_between_a_persons_and_an_agents_label(cx: &mut TestAppContext) {
    for (first, second) in [
        (PairingUse::Person, PairingUse::Agent),
        (PairingUse::Agent, PairingUse::Person),
    ] {
        let mut bench = Bench::new(cx);
        let one = bench.pair.clone();
        let two = bench.desk.client(3, Role::Terminal, "Second");
        set_use(&mut bench, &one, first);
        set_use(&mut bench, &two, second);
        let sent = send_at(&mut bench, 1, Masking::Full, cx);
        assert!(matches!(sent.result, Ok(None)));
        bench.approve(900, true, cx).expect("allow for a time");
        let other = send_at(&mut bench, 3, Masking::Full, cx);
        assert!(covered(&other).is_none());
        assert!(bench.prompts(&other, cx), "{first:?} then {second:?}");
        assert_eq!(use_of(&send_at(&mut bench, 2, Masking::Full, cx)), Some(first));
    }
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// Changing the use ends the client's approvals and cancels its waiting request. No
/// other client is touched.
#[gpui::test]
fn changing_the_use_ends_its_approvals_and_cancels_its_waiting_request(cx: &mut TestAppContext) {
    for (before, after) in [
        (PairingUse::Person, PairingUse::Agent),
        (PairingUse::Agent, PairingUse::Person),
    ] {
        let mut bench = Bench::new(cx);
        let pair = bench.pair.clone();
        let other = bench.desk.client(3, Role::Terminal, "Second");
        set_use(&mut bench, &pair, before);
        for connection in [1, 3] {
            let sent = send_at(&mut bench, connection, Masking::Full, cx);
            assert!(matches!(sent.result, Ok(None)));
            bench.approve(900, true, cx).expect("allow for a time");
        }
        let waiting = bench.run(2, &["another-argument"], cx);
        // An agent's request states no level that the older helper could send.
        let waiting = if before == PairingUse::Agent {
            assert_eq!(waiting.code(), Some(Code::WrongCapability));
            let mut op = bench.op(&["another-argument"]);
            if let Operation::Launch { masking, .. } = &mut op {
                *masking = Masking::Captured;
            }
            bench.desk.send(2, op, cx)
        } else {
            waiting
        };
        assert!(matches!(waiting.result, Ok(None)));
        assert!(bench.desk.access.pending(Instant::now()).is_some());

        set_use(&mut bench, &pair, after);
        assert!(matches!(waiting.reply(), Answer::Failure(Code::Cancelled)));
        assert!(bench.desk.access.pending(Instant::now()).is_none() && bench.desk.access.waiting.is_empty());
        assert_eq!(bench.ended(), ["stopped"], "{before:?} to {after:?}");
        assert_eq!(bench.desk.access.grants().len(), 1);
        bench.desk.attach(4, &other, Role::Terminal);
        assert!(covered(&send_at(&mut bench, 4, Masking::Full, cx)).is_some());
        bench.desk.attach(5, &pair, Role::Terminal);
        let again = send_at(&mut bench, 5, Masking::Full, cx);
        assert!(bench.prompts(&again, cx), "the approval is gone");
    }
    // Only a paired terminal has a use.
    let mut bench = Bench::new(cx);
    let browser = bench.desk.client(5, Role::Browser, "Browser");
    for id in [browser.as_str(), "absent"] {
        assert!(
            bench
                .desk
                .access
                .set_client_use(id, PairingUse::Agent, Instant::now())
                .is_err()
        );
    }
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// A folder that waits to be added was asked for under the old use, so it is cancelled
/// too, with one outcome, and another client's request stays.
#[gpui::test]
fn changing_the_use_cancels_a_folder_that_waits_to_be_added(cx: &mut TestAppContext) {
    for (before, after) in [
        (PairingUse::Person, PairingUse::Agent),
        (PairingUse::Agent, PairingUse::Person),
    ] {
        let mut bench = Bench::new(cx);
        let pair = bench.pair.clone();
        bench.desk.client(3, Role::Terminal, "Second");
        set_use(&mut bench, &pair, before);
        let root = bench.desk.temp.path().canonicalize().expect("temp");
        let (own, others) = (root.join("new-own"), root.join("new-others"));
        assert!(bench.desk.show(1, &own, None, cx).shown());
        assert!(bench.desk.show(3, &others, None, cx).shown());
        let shown = |bench: &mut Bench| -> Vec<PathBuf> {
            let now = Instant::now();
            let asks = bench.desk.access.project_requests(now);
            asks.into_iter().map(|ask| ask.project.path).collect()
        };
        assert_eq!(shown(&mut bench), std::slice::from_ref(&own));

        set_use(&mut bench, &pair, after);
        assert_eq!(
            shown(&mut bench),
            std::slice::from_ref(&others),
            "{before:?} to {after:?}"
        );
        assert_eq!(bench.desk.access.waiting_requests(Instant::now()).len(), 1);
        // The client that asked is told once, and its next question makes no second card.
        bench.desk.attach(4, &pair, Role::Terminal);
        assert_eq!(bench.desk.show(4, &own, None, cx).code(), Some(Code::Cancelled));
        assert_eq!(shown(&mut bench), std::slice::from_ref(&others));
    }
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// The person confirms the use on the pairing card, the pair keeps it, and the
/// desktop states it to that pair only.
#[gpui::test]
fn the_use_is_confirmed_at_pairing_and_stated_by_the_probe(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let now = Instant::now();
    let probe = |bench: &mut Bench, connection: u64, cx: &mut TestAppContext| {
        let op = Operation::DoctorProbe {
            project: None,
            environment: None,
        };
        match bench.desk.send(connection, op, cx).result {
            Ok(Some(ResultBody::Probe { pairing_use, .. })) => pairing_use,
            _ => panic!("no probe answer"),
        }
    };
    // The bench's own pair was stored without a use.
    assert_eq!(probe(&mut bench, 1, cx), None);
    assert_eq!(bench.desk.access.clients()[0].pairing_use, None);
    let card = bench.run(1, &[ARGUMENT], cx);
    assert_eq!(
        bench
            .desk
            .access
            .pending(now)
            .expect("card")
            .run
            .expect("run")
            .pairing_use,
        None
    );
    assert!(bench.prompts(&card, cx));

    for (connection, asked, expected) in [
        (11, Some(PairingUse::Agent), PairingUse::Agent),
        (12, Some(PairingUse::Person), PairingUse::Person),
        (13, None, PairingUse::Person),
    ] {
        bench.desk.access.pair(Role::Terminal, "Desk label", now);
        let begin = Operation::PairBegin {
            pairing_use: asked,
            role: Role::Terminal,
            label: None,
        };
        let begin = bench.desk.send(connection, begin, cx);
        let Ok(Some(ResultBody::PairCode { code })) = &begin.result else {
            panic!("no pairing code");
        };
        assert_eq!(probe(&mut bench, connection, cx), None, "not a pair yet");
        let confirm = Operation::PairConfirm { code: code.clone() };
        let _waiting = bench.desk.send(connection, confirm, cx);
        let card = bench.desk.access.pending(now).expect("pair card");
        assert_eq!(card.pairing_use, Some(expected));
        bench.desk.decide(card.id, true, now, cx).expect("pair");
        let stored = bench.desk.access.clients().pop().expect("the new pair");
        assert_eq!(stored.pairing_use, Some(expected));
        bench.desk.attach(connection + 10, &stored.id, Role::Terminal);
        assert_eq!(probe(&mut bench, connection + 10, cx), Some(expected));
    }
    // A browser's pairing has no use to ask for.
    bench.desk.access.pair(Role::Browser, "Desk label", now);
    let begin = Operation::PairBegin {
        pairing_use: Some(PairingUse::Agent),
        role: Role::Browser,
        label: None,
    };
    assert_eq!(bench.desk.send(31, begin, cx).code(), Some(Code::InvalidRequest));
}

/// The card says when the program file changed lately. The bench's tool is a fresh copy.
#[gpui::test]
fn a_card_says_when_the_program_changed_lately(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let sent = bench.run(1, &[ARGUMENT], cx);
    let run = bench
        .desk
        .access
        .pending(Instant::now())
        .expect("card")
        .run
        .expect("run");
    assert!(run.program_changed.is_some_and(|seconds| seconds < 120));
    assert!(bench.prompts(&sent, cx));
    let op = run_op(&bench.desk.project, None, Path::new("/bin/echo"), &[ARGUMENT]);
    let _sent = bench.desk.send(1, op, cx);
    let run = bench
        .desk
        .access
        .pending(Instant::now())
        .expect("card")
        .run
        .expect("run");
    assert_eq!(run.program_changed, None);
}

/// A bench with the limiter on. Other tests answer more cards in a moment than it allows.
fn limited(cx: &mut TestAppContext) -> Bench {
    let mut bench = Bench::new(cx);
    bench.desk.access.limiter = limiter::Limiter::default();
    bench
}

fn waits(sent: &Sent) -> Option<(Code, u32)> {
    match sent.result {
        Err(Refusal::Wait(code, seconds)) => Some((code, seconds)),
        _ => None,
    }
}

/// Ask on `connection` for a run no approval covers and answer its card with **Deny**.
fn deny(bench: &mut Bench, connection: u64, now: Instant, cx: &mut TestAppContext) {
    let op = bench.op(&["denied"]);
    let sent = bench.desk.send_at(connection, op, now, cx);
    assert!(matches!(sent.result, Ok(None)), "connection {connection} gets a card");
    let card = bench.desk.access.pending(now).expect("a card");
    bench.desk.decide(card.id, false, now, cx).expect("deny");
    assert!(matches!(sent.reply(), Answer::Failure(Code::Denied)));
}

fn kinds(bench: &Bench, kind: AdminKind) -> usize {
    bench.desk.intents(HistoryOperation::Admin(kind))
}

// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]
/// Over the rate there is no card, and no value either under a timed approval, with
/// the vault open and locked. State requests stay free.
#[gpui::test]
fn over_the_rate_a_client_gets_no_card_and_no_value(cx: &mut TestAppContext) {
    let mut bench = limited(cx);
    bench.grant(&[ARGUMENT], 900, true, cx);
    let now = Instant::now();
    for used in 2..=limiter::CLIENT_RATE {
        let sent = bench.run(1, &[ARGUMENT], cx);
        assert_eq!(
            granted(covered(&sent)),
            used,
            "a launch counts once and its receipt does not"
        );
    }
    bench.settle(1, cx);
    let uses = bench.uses().len();
    for argument in [ARGUMENT, "not-covered"] {
        let op = bench.op(&[argument]);
        let sent = bench.desk.send_at(1, op, now, cx);
        assert!(
            matches!(waits(&sent), Some((Code::ClientLimited, 1..=60))),
            "{argument}"
        );
    }
    assert!(bench.desk.access.pending(now).is_none() && bench.desk.access.waiting.is_empty());
    assert_eq!(bench.uses().len(), uses);
    let project = bench.desk.project.to_str().expect("test path").to_owned();
    let check = Operation::CheckBindings {
        project,
        environment: None,
    };
    assert!(matches!(
        bench.desk.send_at(1, check, now, cx).result,
        Ok(Some(ResultBody::Bindings { .. }))
    ));

    bench.desk.access.vault_left(false).expect("lock");
    bench.attach();
    let op = bench.op(&[ARGUMENT]);
    let locked = bench.locked(2, op);
    assert!(
        matches!(waits(&locked), Some((Code::ClientLimited, _))),
        "also while locked"
    );
    assert_eq!(bench.uses().len(), uses);
}

// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]
/// `setup`, `status`, `diagnose` and `watch` all at once, each once a second for
/// three minutes, never meet the limit.
#[gpui::test]
fn asking_for_state_at_a_normal_pace_never_meets_the_limit(cx: &mut TestAppContext) {
    let mut bench = limited(cx);
    let start = Instant::now();
    let project = bench.desk.project.to_str().expect("test path").to_owned();
    for second in 0..180 {
        let now = start + Duration::from_secs(second);
        let mut asked = vec![
            Operation::CheckBindings {
                project: project.clone(),
                environment: None,
            },
            Operation::DoctorProbe {
                project: Some(project.clone()),
                environment: None,
            },
            Operation::ListProjects {},
            Operation::ClientOverview {},
        ];
        if second == 0 {
            asked.push(Operation::ShowProject {
                project: project.clone(),
                environment: None,
            });
        }
        for op in asked {
            let name = format!("{op:?}");
            let sent = bench.desk.send_at(1, op, now, cx);
            assert!(matches!(sent.result, Ok(Some(_))), "{second} s: {name}");
        }
    }
}

// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]
/// Two labels that take turns meet the shared rate.
#[gpui::test]
fn two_labels_together_meet_the_shared_rate(cx: &mut TestAppContext) {
    let mut bench = limited(cx);
    bench.desk.client(3, Role::Terminal, "Second");
    bench.desk.client(4, Role::Terminal, "Third");
    let now = Instant::now();
    let show = |bench: &mut Bench, connection, cx: &mut TestAppContext| {
        let op = Operation::ShowProject {
            project: bench.desk.project.to_str().expect("test path").into(),
            environment: None,
        };
        bench.desk.send_at(connection, op, now, cx)
    };
    for _ in 0..limiter::SHARED_RATE / 2 {
        assert!(show(&mut bench, 1, cx).shown() && show(&mut bench, 3, cx).shown());
    }
    // The third label asked for nothing yet and finds the shared rate used up.
    assert_eq!(waits(&show(&mut bench, 4, cx)), Some((Code::ClientLimited, 60)));
}

// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]
/// Three denials in a row pause that client only, also under a timed approval, until
/// the person resumes it. Both are recorded.
#[gpui::test]
fn three_denials_pause_one_client_until_the_person_resumes_it(cx: &mut TestAppContext) {
    let mut bench = limited(cx);
    let pair = bench.pair.clone();
    bench.desk.client(3, Role::Terminal, "Second");
    bench.grant(&[ARGUMENT], 900, true, cx);
    bench.settle(1, cx);
    let now = Instant::now();
    for _ in 0..3 {
        assert_eq!(kinds(&bench, AdminKind::ClientPaused), 0);
        deny(&mut bench, 1, now, cx);
    }
    assert_eq!(kinds(&bench, AdminKind::ClientPaused), 1);
    let uses = bench.uses().len();
    for argument in [ARGUMENT, "not-covered"] {
        let op = bench.op(&[argument]);
        assert_eq!(
            waits(&bench.desk.send_at(2, op, now, cx)),
            Some((Code::CoolingDown, 300))
        );
    }
    assert!(bench.desk.access.pending(now).is_none());
    assert_eq!(bench.uses().len(), uses);
    let row = |bench: &Bench| bench.desk.access.clients()[0].pause.map(|(reason, _)| reason);
    assert_eq!(row(&bench), Some(PauseReason::Denied));
    // The client may still ask why.
    let overview = bench.desk.send_at(2, Operation::ClientOverview {}, now, cx);
    let Ok(Some(ResultBody::Overview {
        paused: Some(paused), ..
    })) = overview.result
    else {
        panic!("the overview names the pause");
    };
    assert_eq!(paused.seconds_left, Some(300));
    // Another client gets its card.
    let op = bench.op(&["other"]);
    let other = bench.desk.send_at(3, op, now, cx);
    assert!(matches!(other.result, Ok(None)));
    let card = bench.desk.access.pending(now).expect("a card").id;
    bench.desk.decide(card, true, now, cx).expect("allow");

    // Input alone does not lift it. **Resume** does, once.
    bench.desk.access.person_is_back(now);
    assert_eq!(row(&bench), Some(PauseReason::Denied));
    bench.desk.access.resume_client(&pair, now).expect("resume");
    assert_eq!((row(&bench), kinds(&bench, AdminKind::ClientResumed)), (None, 1));
    assert!(bench.desk.access.resume_client(&pair, now).is_err());
    let op = bench.op(&[ARGUMENT]);
    assert!(covered(&bench.desk.send_at(2, op, now, cx)).is_some());
}

// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]
/// Six denials in ten minutes pause every terminal client. A card that already waits
/// is answered, not shown, and each client is resumed by itself.
#[gpui::test]
fn six_denials_across_clients_pause_every_terminal(cx: &mut TestAppContext) {
    let mut bench = limited(cx);
    let second = bench.desk.client(3, Role::Terminal, "Second");
    for (connection, name) in [(4, "Third"), (5, "Fourth")] {
        bench.desk.client(connection, Role::Terminal, name);
    }
    let start = Instant::now();
    for (minute, connection) in [1, 3, 4, 1, 3].into_iter().enumerate() {
        let now = start + Duration::from_secs(60 * u64::try_from(minute).expect("small"));
        deny(&mut bench, connection, now, cx);
    }
    let now = start + Duration::from_secs(300);
    let op = bench.op(&["sixth"]);
    let sixth = bench.desk.send_at(4, op, now, cx);
    let op = bench.op(&["behind"]);
    let behind = bench.desk.send_at(5, op, now, cx);
    // A folder that waits to be added is dropped too.
    let folder = bench.desk.temp.path().canonicalize().expect("temp").join("new");
    let show = Operation::ShowProject {
        project: folder.to_str().expect("test path").into(),
        environment: None,
    };
    assert!(bench.desk.send_at(1, show, now, cx).shown());
    assert!(matches!((&sixth.result, &behind.result), (Ok(None), Ok(None))));
    let card = bench.desk.access.pending(now).expect("the oldest card").id;
    bench.desk.decide(card, false, now, cx).expect("deny");
    assert!(matches!(sixth.reply(), Answer::Failure(Code::Denied)));
    assert!(matches!(behind.reply(), Answer::Failure(Code::CoolingDown)));
    assert!(bench.desk.access.pending(now).is_none() && bench.desk.access.project_requests(now).is_empty());
    let clients = bench.desk.access.clients();
    assert_eq!(clients.len(), 4);
    assert!(clients.iter().all(|client| {
        client
            .pause
            .is_some_and(|(reason, _)| reason == PauseReason::DeniedTogether)
    }));
    assert_eq!(kinds(&bench, AdminKind::ClientPaused), 4);

    bench.desk.access.resume_client(&second, now).expect("resume one");
    let ask = |bench: &mut Bench, connection, now, cx: &mut TestAppContext| {
        let op = bench.op(&["again"]);
        bench.desk.send_at(connection, op, now, cx)
    };
    assert!(matches!(ask(&mut bench, 3, now, cx).result, Ok(None)));
    for connection in [2, 4, 5] {
        let sent = ask(&mut bench, connection, now, cx);
        assert_eq!(waits(&sent), Some((Code::CoolingDown, 300)), "{connection}");
    }
    assert!(matches!(ask(&mut bench, 4, now + limiter::PAUSE, cx).result, Ok(None)));
}

// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]
/// Cards that were shown and ran out pause their client. One that ran out behind
/// others, unseen, counts for nothing, and neither is a denial.
#[gpui::test]
fn only_shown_cards_that_run_out_pause_until_the_person_is_back(cx: &mut TestAppContext) {
    let mut bench = limited(cx);
    let pair = bench.pair.clone();
    let mut now = Instant::now();
    let round = |bench: &mut Bench, shown: bool, now: &mut Instant, cx: &mut TestAppContext| {
        // The broker forgets test connections, which have no worker, on each look.
        bench.attach();
        let op = bench.op(&["ignored"]);
        let sent = bench.desk.send_at(1, op, *now, cx);
        assert!(matches!(sent.result, Ok(None)));
        if shown {
            bench.desk.access.pending(*now).expect("a card");
        }
        *now += Duration::from_secs(60);
        bench.desk.tick(*now, cx);
        // One code for both: the client does not learn whether anyone saw it.
        assert!(matches!(sent.reply(), Answer::Failure(Code::Expired)));
    };
    for _ in 0..4 {
        round(&mut bench, false, &mut now, cx);
    }
    for _ in 0..2 {
        round(&mut bench, true, &mut now, cx);
    }
    assert_eq!(kinds(&bench, AdminKind::ClientPaused), 0);
    round(&mut bench, true, &mut now, cx);
    assert_eq!(kinds(&bench, AdminKind::ClientPaused), 1);
    let row = bench.desk.access.clients().remove(0);
    assert_eq!(
        (row.id, row.pause.map(|(reason, _)| reason)),
        (pair, Some(PauseReason::Unanswered))
    );
    bench.attach();
    let op = bench.op(&["ignored"]);
    assert_eq!(
        waits(&bench.desk.send_at(1, op, now, cx)),
        Some((Code::CoolingDown, 300))
    );
    bench.desk.access.person_is_back(now);
    assert_eq!(kinds(&bench, AdminKind::ClientResumed), 1);
    round(&mut bench, true, &mut now, cx);
}

// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]
/// Two clients wait together, oldest first, each with its own outcome. Removing one
/// ends every connection, so the other's request is cancelled and can be made again.
#[gpui::test]
fn two_waiting_clients_are_answered_oldest_first_and_removing_one_cancels_both(cx: &mut TestAppContext) {
    let mut bench = limited(cx);
    let first = bench.pair.clone();
    bench.desk.client(3, Role::Terminal, "Second");
    let now = Instant::now();
    let ask = |bench: &mut Bench, connection, cx: &mut TestAppContext| {
        let op = bench.op(&["waiting"]);
        let sent = bench.desk.send_at(connection, op, now, cx);
        assert!(matches!(sent.result, Ok(None)));
        sent
    };
    let (one, two) = (ask(&mut bench, 1, cx), ask(&mut bench, 3, cx));
    let card = bench.desk.access.pending(now).expect("a card");
    assert!(recipient(&card).contains("Terminal A"));
    bench.desk.decide(card.id, false, now, cx).expect("deny the first");
    assert!(matches!(one.reply(), Answer::Failure(Code::Denied)));
    assert!(two.replies.try_recv().is_err(), "the second still waits");
    let card = bench.desk.access.pending(now).expect("the next card");
    assert!(recipient(&card).contains("Second"));
    bench.desk.decide(card.id, true, now, cx).expect("allow the second");
    assert!(matches!(two.reply(), Answer::Success(ResultBody::Released { .. })));

    bench.desk.attach(5, &first, Role::Terminal);
    bench.desk.client(6, Role::Terminal, "Third");
    let (_one, _two) = (ask(&mut bench, 5, cx), ask(&mut bench, 6, cx));
    bench.desk.access.revoke_client(&first).expect("remove the first");
    let left = bench.desk.access.waiting_requests(now).len();
    let last: Vec<_> = bench.desk.access.history_rows().into_iter().take(3).collect();
    assert_eq!(left, 0);
    assert_eq!(
        last.iter()
            .filter(|row| row.operation == HistoryOperation::Run && row.outcome == HistoryOutcome::Cancelled)
            .count(),
        2
    );
}

#[gpui::test]
fn worktree_copy_never_extends_a_timed_grant(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let target = worktree_tests::linked(&bench.desk, "topic");
    bench.grant(&[ARGUMENT], 900, false, cx);
    bench.settle(1, cx);
    worktree_tests::add(&mut bench.desk, &target, None, cx);
    let card = bench.desk.access.project_requests(Instant::now()).remove(0);
    worktree_tests::confirm(&mut bench.desk, card.id, cx).unwrap();
    assert_eq!(bench.desk.access.grants().len(), 1);
    let op = run_op(&target, None, &bench.tool, &[ARGUMENT]);
    let sent = bench.desk.send(1, op, cx);
    assert!(bench.prompts(&sent, cx));
}
