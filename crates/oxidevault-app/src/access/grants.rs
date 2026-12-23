//! Approvals for a limited time. Each covers one exact run plan and lives in this process's
//! memory only: nothing here is serialized, logged or formatted, and no type derives `Debug`.
//!
//! A grant marked to keep working after the vault locks owns a [`Holder`]: a copy of the
//! values of its own bindings in the core's wiping container. Dropping the grant wipes them.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-18] [DES-GRANT]
//! @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-1] [FR-2] [DES-SEC]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nix::time::{ClockId, clock_gettime};
use oxidevault_access::history::{GrantEndReason, MAX_ACTIVE_GRANTS, grant_use_limit, valid_grant_lifetime};
use oxidevault_access::protocol::Masking;
use oxidevault_core::{AccessFieldValue, AccessRevision, EntryId};

use super::launch;
use super::store::Binding;

/// The end reason recorded when an entry a grant covers changed in any way, or its
/// revision could not be computed. Every caller and test names this constant.
///
/// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-2] [DES-DATA]
pub(super) const ENTRY_CHANGED: GrantEndReason = GrantEndReason::EntryChanged;

/// One reading of a clock for grant lifetimes, or `None` when it could not be read.
pub(super) type ClockSource = Box<dyn FnMut() -> Option<Duration>>;

/// Time on `CLOCK_MONOTONIC_RAW`, which counts time the machine was asleep and does not
/// follow changes to the wall clock, so a lifetime is measured in elapsed time whatever
/// the wall clock does. `None` when the clock cannot be read.
///
/// `nix` does not name this clock for Apple targets, so the identifier is built from the
/// C library's constant with the safe [`ClockId::from_raw`].
///
/// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-1] [DES-SEC]
pub(crate) fn raw_monotonic() -> Option<Duration> {
    let now = clock_gettime(ClockId::from_raw(nix::libc::CLOCK_MONOTONIC_RAW)).ok()?;
    // A negative or out-of-range reading is no reading: it would wrap into a far future.
    let seconds = u64::try_from(now.tv_sec()).ok()?;
    let nanos = u32::try_from(now.tv_nsec()).ok().filter(|n| *n < 1_000_000_000)?;
    Some(Duration::new(seconds, nanos))
}

/// The clock grant lifetimes are measured on. The source is injected so a test can move it.
///
/// A reading is refused when the source fails or goes back: either means the elapsed time
/// is unknown, and an unknown elapsed time must end a grant rather than extend it.
///
/// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-1] [DES-SEC] [DES-ERR]
pub(super) struct Continuous {
    source: ClockSource,
    last: Option<Duration>,
}

impl Continuous {
    pub(super) fn new(source: ClockSource) -> Self {
        Self { source, last: None }
    }

    /// The system's raw monotonic clock.
    pub(super) fn raw() -> Self {
        Self::new(Box::new(raw_monotonic))
    }

    /// Sample from the grant checks at the start of the broker tick.
    pub(super) fn sampled(&self) -> Option<Duration> {
        self.last
    }

    /// The time now, or `None` when it cannot be known.
    pub(super) fn now(&mut self) -> Option<Duration> {
        let now = (self.source)()?;
        if self.last.is_some_and(|last| now < last) {
            return None;
        }
        self.last = Some(now);
        Some(now)
    }
}

/// The values of one grant's bindings, by binding identifier. Separate from the vault
/// session: it is filled once at approval and never refreshed.
pub(super) struct Holder(BTreeMap<String, AccessFieldValue>);

impl Holder {
    pub(super) fn new(values: BTreeMap<String, AccessFieldValue>) -> Self {
        Self(values)
    }

    pub(super) fn value(&self, binding: &str) -> Option<&AccessFieldValue> {
        self.0.get(binding)
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &AccessFieldValue> {
        self.0.values()
    }
}

/// Releases made from a holder while the vault was locked or local access was idle.
#[derive(Clone, Default)]
pub(super) struct Unattended {
    pub count: u32,
    /// UTC, RFC 3339.
    pub first: Option<String>,
    pub last: Option<String>,
}

/// What the person approved, and the limits of the approval.
pub(super) struct Terms {
    pub pair: String,
    pub scope: launch::Scope,
    pub program: PathBuf,
    pub identity: launch::Identity,
    pub argv: Vec<String>,
    /// How the output of the approved run is protected. A request with less is not covered.
    pub masking: Masking,
    pub bindings: Vec<Binding>,
    /// Template keys that receive a vault field. Names only.
    pub keys: Vec<String>,
    pub lifetime_secs: u32,
    pub holder: Option<Holder>,
    /// What each bound field held at approval, by binding identifier, as a digest keyed
    /// with `salt`. Compared after a vault change, so only a grant whose own field
    /// changed ends. The salt is random per grant and both stay in memory.
    pub marks: BTreeMap<String, [u8; 32]>,
    /// The revision of every entry the grant covers at approval, under `salt`. Any move,
    /// recycle, delete or edit of one of them changes its revision and ends the grant.
    /// Memory only, like the salt: never journalled, recorded or formatted.
    pub revisions: Vec<(EntryId, AccessRevision)>,
    pub salt: [u8; 32],
    /// Wall-clock end in Unix seconds, for display only.
    pub expires_at: u64,
}

/// The mark of one field value under a grant's salt.
pub(super) fn mark(salt: &[u8; 32], value: &AccessFieldValue) -> [u8; 32] {
    use sha2::Digest as _;
    let mut hash = sha2::Sha256::new();
    hash.update(salt);
    hash.update(value.as_str().as_bytes());
    hash.finalize().into()
}

pub(super) struct Grant {
    /// Counted per desktop process. History names the grant by it. No client receives it.
    pub ordinal: u64,
    pub terms: Terms,
    /// End on the continuous clock. Fixed at approval: a use never moves it.
    pub ends: Duration,
    pub used: u32,
    pub limit: u32,
    pub unattended: Unattended,
}

impl Grant {
    pub(super) fn name(&self) -> String {
        format!("grant-{}", self.ordinal)
    }

    pub(super) fn held(&self) -> bool {
        self.terms.holder.is_some()
    }

    /// The parts of a request that are compared without reading a file. The template
    /// digest, the program's identity and the bindings are compared by the broker next.
    ///
    /// Another pairing's label never matches, whatever its use. The masking level is the
    /// client's own statement: this stops an honest client from doing less than was approved.
    ///
    /// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-8] [DES-API] [DES-SEC]
    fn covers(&self, asked: &Asked<'_>) -> bool {
        self.terms.pair == asked.pair
            && self.terms.scope.project == asked.project
            && self.terms.scope.environment.as_deref() == asked.environment
            && self.terms.program == asked.program
            && self.terms.argv == asked.argv
            && self.terms.masking.covers(asked.masking)
    }
}

/// The parts of a launch request that an approval is compared with.
#[derive(Clone, Copy)]
pub(super) struct Asked<'a> {
    pub pair: &'a str,
    pub project: &'a Path,
    pub environment: Option<&'a str>,
    pub program: &'a Path,
    pub argv: &'a [String],
    /// The level that applies: always [`Masking::Full`] for an agent's pairing.
    pub masking: Masking,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Refused {
    /// Not one of the fixed options and not a custom time inside the allowed range.
    Lifetime,
    /// [`MAX_ACTIVE_GRANTS`] grants are active.
    Full,
}

#[derive(Default)]
pub(super) struct Grants {
    last: u64,
    active: Vec<Grant>,
}

impl Grants {
    pub(super) fn full(&self) -> bool {
        self.active.len() >= MAX_ACTIVE_GRANTS
    }

    pub(super) fn is_empty(&self) -> bool {
        self.active.is_empty()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Grant> {
        self.active.iter()
    }

    pub(super) fn held(&self) -> usize {
        self.active.iter().filter(|grant| grant.held()).count()
    }

    pub(super) fn get(&self, ordinal: u64) -> Option<&Grant> {
        self.active.iter().find(|grant| grant.ordinal == ordinal)
    }

    pub(super) fn get_mut(&mut self, ordinal: u64) -> Option<&mut Grant> {
        self.active.iter_mut().find(|grant| grant.ordinal == ordinal)
    }

    /// Check the lifetime and the cap without changing anything, so a refusal can be
    /// reported before the approval is consumed.
    pub(super) fn admits(&self, lifetime_secs: u32) -> Result<u32, Refused> {
        if !valid_grant_lifetime(lifetime_secs) {
            return Err(Refused::Lifetime);
        }
        let limit = grant_use_limit(lifetime_secs).ok_or(Refused::Lifetime)?;
        if self.full() {
            return Err(Refused::Full);
        }
        Ok(limit)
    }

    /// Add a grant. The lifetime and the cap are checked again here, under the same
    /// exclusive borrow as the insertion.
    pub(super) fn create(&mut self, terms: Terms, now: Duration) -> Result<u64, Refused> {
        let limit = self.admits(terms.lifetime_secs)?;
        self.last += 1;
        self.active.push(Grant {
            ordinal: self.last,
            ends: now.saturating_add(Duration::from_secs(u64::from(terms.lifetime_secs))),
            terms,
            used: 0,
            limit,
            unattended: Unattended::default(),
        });
        Ok(self.last)
    }

    /// The first grant that covers this request. One command may have several, each approved
    /// at another masking level. Without the vault only one that is `held` can serve.
    pub(super) fn covering(&self, asked: &Asked<'_>, held: bool) -> Option<u64> {
        self.active
            .iter()
            .find(|grant| (grant.held() || !held) && grant.covers(asked))
            .map(|grant| grant.ordinal)
    }

    /// Why a grant can no longer be used, by time or by count.
    pub(super) fn spent(&self, ordinal: u64, now: Duration) -> Option<GrantEndReason> {
        let grant = self.get(ordinal)?;
        if now >= grant.ends {
            Some(GrantEndReason::Lifetime)
        } else if grant.used >= grant.limit {
            Some(GrantEndReason::UseCount)
        } else {
            None
        }
    }

    /// Count one use. The time and count limits are checked under the same exclusive
    /// borrow as the increment, so no two callers can take the last use.
    ///
    /// # Errors
    /// The reason the grant must end. `Stopped` when it no longer exists.
    pub(super) fn take_use(&mut self, ordinal: u64, now: Duration) -> Result<u32, GrantEndReason> {
        if let Some(reason) = self.spent(ordinal, now) {
            return Err(reason);
        }
        let grant = self.get_mut(ordinal).ok_or(GrantEndReason::Stopped)?;
        grant.used += 1;
        Ok(grant.used)
    }

    /// Take a grant out. Dropping it wipes its holder.
    pub(super) fn remove(&mut self, ordinal: u64) -> Option<Grant> {
        let index = self.active.iter().position(|grant| grant.ordinal == ordinal)?;
        Some(self.active.remove(index))
    }

    pub(super) fn matching(&self, ends: impl Fn(&Grant) -> bool) -> Vec<u64> {
        self.active
            .iter()
            .filter(|grant| ends(grant))
            .map(|grant| grant.ordinal)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Barrier, Mutex};
    use std::thread;

    use oxidevault_access::history::{GRANT_LIFETIMES, MAX_GRANT_LIFETIME, MIN_GRANT_LIFETIME};

    use super::*;

    fn terms(project: &Path, lifetime_secs: u32, argument: &str) -> Terms {
        let program = PathBuf::from("/bin/echo");
        let (scope, _) = launch::Scope::prepare(project.to_path_buf(), None).expect("synthetic scope");
        Terms {
            pair: "pair-a".into(),
            scope,
            identity: launch::Identity::executable(&program).expect("program"),
            program,
            argv: vec![argument.into()],
            masking: Masking::Off,
            bindings: vec![],
            keys: vec![],
            lifetime_secs,
            holder: None,
            marks: BTreeMap::new(),
            revisions: vec![],
            salt: [0; 32],
            expires_at: 1,
        }
    }

    fn project() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().expect("project");
        let dir = launch::project(temp.path()).expect("canonical project");
        std::fs::write(dir.join(".env.oxidevault"), "SAMPLE={{sample}}\n").expect("template");
        (temp, dir)
    }

    #[test]
    fn the_broker_accepts_the_four_options_and_a_custom_time_in_range_only() {
        let (_temp, dir) = project();
        for (seconds, uses) in [
            (GRANT_LIFETIMES[0], 100),
            (GRANT_LIFETIMES[1], 200),
            (GRANT_LIFETIMES[2], 400),
            (GRANT_LIFETIMES[3], 1_600),
            (MIN_GRANT_LIFETIME, 100),
            (MAX_GRANT_LIFETIME, 4_800),
            (901, 200),
        ] {
            let mut grants = Grants::default();
            let id = grants
                .create(terms(&dir, seconds, "a"), Duration::from_secs(10))
                .expect("lifetime in range");
            let grant = grants.get(id).expect("grant");
            assert_eq!(grant.limit, uses, "{seconds} s");
            assert_eq!(grant.ends, Duration::from_secs(10 + u64::from(seconds)));
        }
        for seconds in [0, 1, MIN_GRANT_LIFETIME - 1, MAX_GRANT_LIFETIME + 1, u32::MAX] {
            let mut grants = Grants::default();
            assert_eq!(grants.admits(seconds), Err(Refused::Lifetime), "{seconds} s");
            assert_eq!(
                grants.create(terms(&dir, seconds, "a"), Duration::ZERO).err(),
                Some(Refused::Lifetime)
            );
            assert!(grants.is_empty());
        }
    }

    #[test]
    fn a_grant_ends_on_time_and_a_use_does_not_extend_it() {
        let (_temp, dir) = project();
        let mut grants = Grants::default();
        let start = Duration::from_secs(1_000);
        let id = grants.create(terms(&dir, 900, "a"), start).expect("grant");
        let last = start + Duration::from_secs(899);
        assert_eq!(grants.take_use(id, last), Ok(1));
        assert_eq!(grants.take_use(id, last), Ok(2));
        // Two uses in the last second did not move the end.
        assert_eq!(grants.get(id).expect("grant").ends, start + Duration::from_secs(900));
        assert_eq!(
            grants.take_use(id, start + Duration::from_secs(900)),
            Err(GrantEndReason::Lifetime)
        );
        assert_eq!(grants.get(id).expect("grant").used, 2);
    }

    /// A clock source the test sets, in seconds. `None` is a failed read.
    fn scripted(readings: Arc<Mutex<Option<u64>>>) -> Continuous {
        Continuous::new(Box::new(move || {
            readings.lock().expect("readings").map(Duration::from_secs)
        }))
    }

    #[test]
    fn the_grant_clock_reads_the_raw_monotonic_clock() {
        // Bracketed by two direct reads of the raw clock. The uptime clock behind the
        // standard monotonic type stops during sleep, so on a machine that has ever slept
        // a reading from it would fall below the first bracket.
        let raw =
            || Duration::from(clock_gettime(ClockId::from_raw(nix::libc::CLOCK_MONOTONIC_RAW)).expect("raw clock"));
        let before = raw();
        let reading = raw_monotonic().expect("the raw clock can be read");
        let after = raw();
        assert!(before <= reading && reading <= after);
        let mut clock = Continuous::raw();
        let first = clock.now().expect("reading");
        assert!(clock.now().expect("reading") >= first);
    }

    #[test]
    fn a_failed_read_or_a_step_back_gives_no_time() {
        let readings = Arc::new(Mutex::new(Some(100)));
        let mut clock = scripted(readings.clone());
        assert_eq!(clock.now(), Some(Duration::from_secs(100)));
        *readings.lock().expect("readings") = None;
        assert_eq!(clock.now(), None, "a failed read");
        *readings.lock().expect("readings") = Some(99);
        assert_eq!(clock.now(), None, "a reading earlier than the last one");
        *readings.lock().expect("readings") = Some(160);
        assert_eq!(clock.now(), Some(Duration::from_secs(160)));
    }

    #[test]
    fn competing_requests_take_exactly_the_use_limit() {
        let (_temp, dir) = project();
        let mut grants = Grants::default();
        let id = grants.create(terms(&dir, 300, "a"), Duration::ZERO).expect("grant");
        let limit = grants.get(id).expect("grant").limit as usize;
        let grants = Arc::new(Mutex::new(grants));
        let workers = 8;
        let start = Arc::new(Barrier::new(workers));
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                let (grants, start) = (grants.clone(), start.clone());
                thread::spawn(move || {
                    start.wait();
                    (0..limit)
                        .filter(|_| {
                            grants
                                .lock()
                                .expect("grants")
                                .take_use(id, Duration::from_secs(1))
                                .is_ok()
                        })
                        .count()
                })
            })
            .collect();
        let taken: usize = handles.into_iter().map(|h| h.join().expect("worker")).sum();
        assert_eq!(taken, limit);
        let grants = grants.lock().expect("grants");
        assert_eq!(grants.get(id).expect("grant").used as usize, limit);
        assert_eq!(grants.spent(id, Duration::from_secs(1)), Some(GrantEndReason::UseCount));
    }

    #[test]
    fn competing_approvals_create_at_most_eight_grants() {
        let (_temp, dir) = project();
        let grants = Arc::new(Mutex::new(Grants::default()));
        let workers = 24;
        let start = Arc::new(Barrier::new(workers));
        let handles: Vec<_> = (0..workers)
            .map(|worker| {
                let (grants, start) = (grants.clone(), start.clone());
                let terms = terms(&dir, 900, &format!("argument-{worker}"));
                thread::spawn(move || {
                    start.wait();
                    grants.lock().expect("grants").create(terms, Duration::ZERO)
                })
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().expect("worker")).collect();
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), MAX_ACTIVE_GRANTS);
        assert!(results.iter().all(|r| r.is_ok() || *r == Err(Refused::Full)));
        let mut grants = grants.lock().expect("grants");
        assert!(grants.full());
        assert_eq!(grants.admits(900), Err(Refused::Full));
        // An ended grant frees one place, and ordinals are never reused.
        let first = grants.iter().map(|g| g.ordinal).min().expect("a grant");
        assert!(grants.remove(first).is_some());
        let next = grants.create(terms(&dir, 900, "later"), Duration::ZERO).expect("place");
        assert_eq!(next, MAX_ACTIVE_GRANTS as u64 + 1);
    }

    #[test]
    fn only_the_named_plan_is_covered() {
        let (_temp, dir) = project();
        let mut grants = Grants::default();
        let id = grants.create(terms(&dir, 900, "a"), Duration::ZERO).expect("grant");
        let echo = Path::new("/bin/echo");
        let argv = vec!["a".to_owned()];
        let covering = |pair: &str, project: &Path, environment: Option<&str>, program: &Path, argv: &[String]| {
            let asked = Asked {
                pair,
                project,
                environment,
                program,
                argv,
                masking: Masking::Full,
            };
            grants.covering(&asked, false)
        };
        assert_eq!(covering("pair-a", &dir, None, echo, &argv), Some(id));
        assert_eq!(covering("pair-b", &dir, None, echo, &argv), None);
        assert_eq!(covering("pair-a", Path::new("/"), None, echo, &argv), None);
        assert_eq!(covering("pair-a", &dir, Some("staging"), echo, &argv), None);
        assert_eq!(covering("pair-a", &dir, None, Path::new("/bin/cat"), &argv), None);
        for other in [vec![], vec!["b".to_owned()], vec!["a".to_owned(), "a".to_owned()]] {
            assert_eq!(covering("pair-a", &dir, None, echo, &other), None);
        }
    }
}
