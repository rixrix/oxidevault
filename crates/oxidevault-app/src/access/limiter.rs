//! How often a paired terminal may ask, and when it has to wait.
//!
//! Only a request that can show a card or release a value is counted. State requests stay
//! free, so a paused client can still learn why it waits. A rate holds for every stretch of
//! one minute, wherever it starts: the limiter remembers when each counted request came. Everything here lives in memory and
//! outlasts a lock, so locking the vault does not give a client a fresh start.
//!
//! Three rules pause: a client denied three times in a row, a client whose cards ran out
//! unanswered three times in a row, and every terminal client together after six denials in
//! ten minutes. A client that switches labels meets the shared rate and the shared denials.
// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use oxidevault_access::protocol::{Code, Operation};

/// Counted requests of one client in one [`WINDOW`].
pub(super) const CLIENT_RATE: u32 = 30;
/// Counted requests of all terminal clients together in one [`WINDOW`].
pub(super) const SHARED_RATE: u32 = 60;
pub(super) const WINDOW: Duration = Duration::from_secs(60);
/// Answers of one kind in a row that pause a client.
const IN_A_ROW: u32 = 3;
/// Denials across all terminal clients within [`DENIAL_WINDOW`] that pause them all.
const SHARED_DENIALS: usize = 6;
const DENIAL_WINDOW: Duration = Duration::from_secs(10 * 60);
pub(super) const PAUSE: Duration = Duration::from_secs(5 * 60);

/// Why a client is paused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PauseReason {
    /// Its requests were denied, one after another.
    Denied,
    /// The requests of all terminal clients together were denied too often.
    DeniedTogether,
    /// Its cards were shown and ran out, one after another.
    Unanswered,
}

/// What an answer to a card changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Change {
    Nothing,
    /// The client that asked is paused.
    Client,
    /// Every terminal client is paused.
    All,
}

/// Whether a request can show a card or release a value. A receipt belongs to a launch that
/// was counted already.
pub(super) fn counted(op: &Operation) -> bool {
    matches!(
        op,
        Operation::Launch { .. }
            | Operation::ShowProject { .. }
            | Operation::WorkflowStatus { .. }
            | Operation::WorktreeOffer { .. }
            | Operation::ScanExact { .. }
            | Operation::GitCredential { .. }
    )
}

/// When each counted request of the last [`WINDOW`] came, oldest first. It never holds more
/// than the rate it is asked about.
#[derive(Default)]
struct Window {
    times: VecDeque<Instant>,
}

impl Window {
    /// The time until the oldest request is a minute old, when the last minute already
    /// holds `limit` requests.
    fn full(&mut self, limit: u32, now: Instant) -> Option<Duration> {
        while self
            .times
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= WINDOW)
        {
            self.times.pop_front();
        }
        let oldest = self.times.front().filter(|_| self.times.len() >= limit as usize)?;
        Some(WINDOW.saturating_sub(now.saturating_duration_since(*oldest)))
    }
}

#[derive(Default)]
struct Client {
    window: Window,
    denials: u32,
    unanswered: u32,
    paused: Option<(PauseReason, Instant)>,
}

#[derive(Default)]
pub(super) struct Limiter {
    clients: BTreeMap<String, Client>,
    shared: Window,
    denials: VecDeque<Instant>,
    /// The end of the pause of every terminal client.
    all: Option<Instant>,
    /// Clients the person resumed during that pause.
    lifted: BTreeSet<String>,
    #[cfg(test)]
    off: bool,
}

impl Limiter {
    /// For tests of other rules, which answer many cards in a moment.
    #[cfg(all(test, target_os = "macos", target_arch = "aarch64", debug_assertions))]
    pub(super) fn off() -> Self {
        Self {
            off: true,
            ..Self::default()
        }
    }

    /// Why `pair` is paused now and when that ends, the later one of its own and the shared.
    pub(super) fn paused(&self, pair: &str, now: Instant) -> Option<(PauseReason, Instant)> {
        self.standing(pair).filter(|(_, until)| now < *until)
    }

    /// The pause of `pair` as it stands. [`Self::settle`] drops one that is over.
    pub(super) fn standing(&self, pair: &str) -> Option<(PauseReason, Instant)> {
        let own = self.clients.get(pair).and_then(|client| client.paused);
        let all = self
            .all
            .filter(|_| !self.lifted.contains(pair))
            .map(|until| (PauseReason::DeniedTogether, until));
        own.into_iter().chain(all).max_by_key(|(_, until)| *until)
    }

    // @see docs/specs/320-approvals/spec.md [FR-5]
    // @see docs/specs/320-approvals/design.md [DES-LIMIT]
    /// Count one request, or say how long its client has to wait. A refused request uses up
    /// nothing, so one busy client cannot spend what the others share.
    pub(super) fn admit(&mut self, pair: &str, now: Instant) -> Result<(), (Code, Duration)> {
        #[cfg(test)]
        if self.off {
            return Ok(());
        }
        if let Some((_, until)) = self.paused(pair, now) {
            return Err((Code::CoolingDown, until.saturating_duration_since(now)));
        }
        let window = &mut self.clients.entry(pair.to_owned()).or_default().window;
        if let Some(wait) = window.full(CLIENT_RATE, now) {
            return Err((Code::ClientLimited, wait));
        }
        if let Some(wait) = self.shared.full(SHARED_RATE, now) {
            return Err((Code::ClientLimited, wait));
        }
        window.times.push_back(now);
        self.shared.times.push_back(now);
        Ok(())
    }

    /// The person denied a request of `pair`.
    pub(super) fn denied(&mut self, pair: &str, now: Instant) -> Change {
        #[cfg(test)]
        if self.off {
            return Change::Nothing;
        }
        let client = self.clients.entry(pair.to_owned()).or_default();
        client.unanswered = 0;
        client.denials += 1;
        let alone = client.denials >= IN_A_ROW;
        if alone {
            client.denials = 0;
            client.paused = Some((PauseReason::Denied, now + PAUSE));
        }
        self.denials
            .retain(|at| now.saturating_duration_since(*at) < DENIAL_WINDOW);
        self.denials.push_back(now);
        if self.denials.len() >= SHARED_DENIALS {
            self.all = Some(now + PAUSE);
            self.lifted.clear();
            return Change::All;
        }
        if alone { Change::Client } else { Change::Nothing }
    }

    /// The person allowed a request of `pair`.
    pub(super) fn allowed(&mut self, pair: &str) {
        if let Some(client) = self.clients.get_mut(pair) {
            (client.denials, client.unanswered) = (0, 0);
        }
    }

    /// A card of `pair` was shown and nobody answered it. It is no denial.
    pub(super) fn unanswered(&mut self, pair: &str, now: Instant) -> Change {
        #[cfg(test)]
        if self.off {
            return Change::Nothing;
        }
        let client = self.clients.entry(pair.to_owned()).or_default();
        client.unanswered += 1;
        if client.unanswered < IN_A_ROW {
            return Change::Nothing;
        }
        client.unanswered = 0;
        client.paused = Some((PauseReason::Unanswered, now + PAUSE));
        Change::Client
    }

    /// The person used the window, so somebody is there to answer cards again. Returns the
    /// clients that may ask again because of it.
    pub(super) fn person_is_back(&mut self, now: Instant) -> Vec<String> {
        let mut back = Vec::new();
        for (pair, client) in &mut self.clients {
            if let Some((PauseReason::Unanswered, until)) = client.paused {
                client.paused = None;
                if now < until {
                    back.push(pair.clone());
                }
            }
        }
        back.retain(|pair| self.paused(pair, now).is_none());
        back
    }

    /// The person resumed `pair`. Returns whether it was paused.
    pub(super) fn resume(&mut self, pair: &str, now: Instant) -> bool {
        let paused = self.paused(pair, now).is_some();
        if let Some(client) = self.clients.get_mut(pair) {
            (client.paused, client.denials, client.unanswered) = (None, 0, 0);
        }
        if self.all.is_some() {
            self.lifted.insert(pair.to_owned());
        }
        paused
    }

    /// The pair was revoked. Its denials still count for the clients that remain.
    pub(super) fn forget(&mut self, pair: &str) {
        self.clients.remove(pair);
        self.lifted.remove(pair);
    }

    /// Drop the pauses that are over. Returns whether there was one.
    pub(super) fn settle(&mut self, now: Instant) -> bool {
        let mut over = false;
        for client in self.clients.values_mut() {
            if client.paused.is_some_and(|(_, until)| now >= until) {
                client.paused = None;
                over = true;
            }
        }
        if self.all.is_some_and(|until| now >= until) {
            self.all = None;
            self.lifted.clear();
            over = true;
        }
        over
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn wait(result: Result<(), (Code, Duration)>) -> (Code, u64) {
        let (code, wait) = result.expect_err("refused");
        (code, wait.as_secs())
    }

    // @see docs/specs/320-approvals/spec.md [FR-5]
    // @see docs/specs/320-approvals/design.md [DES-LIMIT]
    #[test]
    fn a_client_has_its_own_rate_and_a_refusal_uses_up_nothing() {
        let start = Instant::now();
        let mut limiter = Limiter::default();
        for _ in 0..CLIENT_RATE {
            limiter.admit("a", start).expect("inside the rate");
        }
        for _ in 0..200 {
            assert_eq!(wait(limiter.admit("a", start + SECOND)), (Code::ClientLimited, 59));
        }
        // The refused requests of A left the other half of the shared rate alone.
        for _ in 0..CLIENT_RATE {
            limiter.admit("b", start + SECOND).expect("another client");
        }
        assert_eq!(wait(limiter.admit("c", start + SECOND)), (Code::ClientLimited, 59));
        for pair in ["a", "b", "c"] {
            limiter.admit(pair, start + WINDOW + SECOND).expect("a new minute");
        }
    }

    #[test]
    fn no_minute_holds_more_than_the_rate_wherever_it_starts() {
        let start = Instant::now();
        let mut limiter = Limiter::default();
        limiter.admit("a", start).expect("the first");
        for _ in 1..CLIENT_RATE {
            limiter.admit("a", start + 59 * SECOND).expect("inside the rate");
        }
        // Only the first request is over a minute old, so one more fits and no burst does.
        limiter.admit("a", start + 61 * SECOND).expect("one is free again");
        assert_eq!(wait(limiter.admit("a", start + 61 * SECOND)), (Code::ClientLimited, 58));
        assert_eq!(wait(limiter.admit("a", start + 118 * SECOND)), (Code::ClientLimited, 1));
        for _ in 1..CLIENT_RATE {
            limiter
                .admit("a", start + 119 * SECOND)
                .expect("those of second 59 are over");
        }
        assert_eq!(wait(limiter.admit("a", start + 120 * SECOND)), (Code::ClientLimited, 1));

        // The shared rate, with clients that each stay inside their own.
        let mut limiter = Limiter::default();
        limiter.admit("b", start).expect("the first");
        for i in 1..SHARED_RATE {
            limiter
                .admit(["b", "c", "d"][i as usize % 3], start + 59 * SECOND)
                .expect("inside");
        }
        limiter.admit("e", start + 61 * SECOND).expect("one is free again");
        assert_eq!(wait(limiter.admit("f", start + 61 * SECOND)), (Code::ClientLimited, 58));
    }

    /// The denials that paused every client still count when the pause is over.
    #[test]
    fn one_more_denial_inside_the_ten_minutes_pauses_every_client_again() {
        let start = Instant::now();
        let mut limiter = Limiter::default();
        for pair in ["a", "b", "c", "d", "e"] {
            limiter.denied(pair, start);
        }
        assert_eq!(limiter.denied("f", start), Change::All);
        let after = start + PAUSE;
        assert!(limiter.settle(after));
        limiter.admit("a", after).expect("the pause is over");
        assert_eq!(limiter.denied("a", after), Change::All);
        assert_eq!(wait(limiter.admit("b", after)), (Code::CoolingDown, 300));
        // Once the six are older than ten minutes, a denial is one denial again.
        let later = start + DENIAL_WINDOW + PAUSE;
        assert!(limiter.settle(later));
        assert_eq!(limiter.denied("b", later), Change::Nothing);
    }

    #[test]
    fn three_denials_in_a_row_pause_one_client_for_five_minutes() {
        let start = Instant::now();
        let mut limiter = Limiter::default();
        assert_eq!(limiter.denied("a", start), Change::Nothing);
        assert_eq!(limiter.denied("a", start), Change::Nothing);
        limiter.allowed("a");
        // The row starts again, and a card nobody answered neither counts nor breaks it.
        assert_eq!(limiter.denied("a", start), Change::Nothing);
        assert_eq!(limiter.unanswered("a", start), Change::Nothing);
        assert_eq!(limiter.denied("a", start), Change::Nothing);
        assert!(limiter.paused("a", start).is_none());
        assert_eq!(limiter.denied("a", start), Change::Client);
        assert_eq!(limiter.paused("a", start), Some((PauseReason::Denied, start + PAUSE)));
        assert_eq!(wait(limiter.admit("a", start + SECOND)), (Code::CoolingDown, 299));
        limiter.admit("b", start).expect("another client is not paused");
        assert!(!limiter.settle(start + PAUSE - SECOND));
        assert!(limiter.settle(start + PAUSE));
        limiter.admit("a", start + PAUSE).expect("the pause is over");
    }

    #[test]
    fn six_denials_in_ten_minutes_pause_every_terminal_and_each_can_be_resumed() {
        let start = Instant::now();
        let mut limiter = Limiter::default();
        limiter.denied("old", start);
        let now = start + DENIAL_WINDOW;
        for pair in ["a", "b", "c", "d", "e"] {
            assert_eq!(limiter.denied(pair, now), Change::Nothing, "the oldest one is too old");
        }
        assert_eq!(limiter.denied("f", now), Change::All);
        for pair in ["a", "f", "never-seen"] {
            assert_eq!(wait(limiter.admit(pair, now)), (Code::CoolingDown, 300));
        }
        assert!(limiter.resume("a", now));
        limiter.admit("a", now).expect("resumed");
        assert_eq!(wait(limiter.admit("b", now)), (Code::CoolingDown, 300), "only that one");
        assert!(limiter.settle(now + PAUSE));
        limiter.admit("b", now + PAUSE).expect("over");
    }

    #[test]
    fn unanswered_cards_pause_until_the_wait_ends_or_the_person_is_back() {
        let start = Instant::now();
        let mut limiter = Limiter::default();
        let ignore = |limiter: &mut Limiter| (0..3).map(|_| limiter.unanswered("a", start)).last();
        assert_eq!(ignore(&mut limiter), Some(Change::Client));
        assert_eq!(
            limiter.paused("a", start).map(|(reason, _)| reason),
            Some(PauseReason::Unanswered)
        );
        limiter.admit("b", start).expect("another client");
        assert_eq!(limiter.person_is_back(start), ["a"]);
        limiter.admit("a", start).expect("somebody is there");
        assert!(limiter.person_is_back(start).is_empty());
        // Input does not lift a pause that the person caused by denying.
        for _ in 0..3 {
            limiter.denied("a", start);
        }
        assert!(limiter.person_is_back(start).is_empty());
        assert_eq!(wait(limiter.admit("a", start)), (Code::CoolingDown, 300));
    }

    #[test]
    fn only_requests_that_can_show_a_card_or_release_a_value_count() {
        let project = || "/synthetic/project".to_owned();
        assert!(counted(&Operation::ShowProject {
            project: project(),
            environment: None
        }));
        for free in [
            Operation::ListProjects {},
            Operation::ClientOverview {},
            Operation::LaunchAck { request: "r1".into() },
            Operation::LaunchFailed { request: "r1".into() },
            Operation::CheckBindings {
                project: project(),
                environment: None,
            },
            Operation::Describe {
                project: project(),
                environment: None,
            },
            Operation::DoctorProbe {
                project: None,
                environment: None,
            },
        ] {
            assert!(!counted(&free), "{free:?}");
        }
    }
}
