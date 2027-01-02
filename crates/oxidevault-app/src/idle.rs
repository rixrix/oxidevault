//! Idle auto-lock timing.
//!
//! @see docs/specs/230-session-safeguards/spec.md [FR-1]
//! @see docs/specs/230-session-safeguards/design.md [DES-OVR]

use std::time::{Duration, Instant};

use gpui::Keystroke;

/// How often the open vault is checked. A check is one or two clock reads. Its timer stands
/// still while the machine sleeps, so after a wake this is also the longest the timer alone can
/// leave the vault on screen. The wake, the window coming to the front, input and every drawn
/// frame check too.
pub const IDLE_CHECK_EVERY: Duration = Duration::from_secs(1);

/// A clock that also counts the time the machine was asleep. `None` when it cannot be read.
pub type SleepClock = Box<dyn Fn() -> Option<Duration>>;

// @see docs/specs/230-session-safeguards/spec.md [FR-1] [FR-2]
// @see docs/specs/230-session-safeguards/design.md [DES-OVR]
/// The system's clock that counts sleep: on macOS the raw monotonic clock that timed approvals
/// use. Elsewhere there is none without another dependency, so idle time is measured with
/// [`Instant`] alone, as before. On Linux that clock stands still while the machine sleeps.
pub fn system_sleep_clock() -> Option<SleepClock> {
    #[cfg(target_os = "macos")]
    return Some(Box::new(crate::access::raw_monotonic));
    #[cfg(not(target_os = "macos"))]
    None
}

/// Tracks the last user input, on [`Instant`] and on a clock that counts sleep. The vault is
/// idle when either says so.
pub struct Activity {
    input: Instant,
    clock: Option<SleepClock>,
    /// The last input on `clock`. `None` when the clock could not be read then.
    counted: Option<Duration>,
}

impl Activity {
    pub fn new(now: Instant, clock: Option<SleepClock>) -> Self {
        let counted = clock.as_ref().and_then(|clock| clock());
        Self {
            input: now,
            clock,
            counted,
        }
    }

    pub fn touch(&mut self, now: Instant) {
        self.input = now;
        self.counted = self.clock.as_ref().and_then(|clock| clock());
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-1] [FR-2]
    // @see docs/specs/230-session-safeguards/design.md [DES-OVR]
    /// Fails closed: when the clock that counts sleep cannot be read, or went back, the time
    /// since the last input is unknown and the vault counts as idle.
    pub fn is_idle(&self, now: Instant, timeout: Duration) -> bool {
        if now.saturating_duration_since(self.input) >= timeout {
            return true;
        }
        let Some(clock) = &self.clock else { return false };
        let elapsed = clock()
            .zip(self.counted)
            .and_then(|(now, input)| now.checked_sub(input));
        elapsed.is_none_or(|elapsed| elapsed >= timeout)
    }
}

/// Tells a key that a person presses from one that repeats because it is held down. Something that
/// lies on the keyboard must not keep the vault open, whether its key moves, deletes or types.
#[derive(Default)]
pub struct Keys {
    /// The last key that went down and was not seen to come up again.
    down: Option<Keystroke>,
    repeating: bool,
}

impl Keys {
    // @see docs/specs/230-session-safeguards/spec.md [FR-1] [FR-2]
    // @see docs/specs/230-session-safeguards/design.md [DES-OVR]
    /// A key went down. True if a person pressed it: the same key again, with no release and no
    /// other key in between, is a repeat.
    pub fn pressed(&mut self, key: &Keystroke) -> bool {
        self.repeating = self.down.as_ref() == Some(key);
        if !self.repeating {
            self.down = Some(key.clone());
        }
        !self.repeating
    }

    /// Any key or modifier came up.
    pub fn released(&mut self) {
        *self = Self::default();
    }

    /// Whether text that reaches a field now was typed, and not repeated by a held key. Text
    /// from an input method arrives without any key before it.
    pub fn types(&self) -> bool {
        !self.repeating
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(60);

    fn activity(start: Option<Duration>) -> (Activity, Rc<Cell<Option<Duration>>>, Instant) {
        let reading = Rc::new(Cell::new(start));
        let source = reading.clone();
        let now = Instant::now();
        (Activity::new(now, Some(Box::new(move || source.get()))), reading, now)
    }

    #[test]
    fn either_clock_alone_makes_the_vault_idle() {
        let start = Duration::from_secs(1_000);
        let (mut activity, reading, now) = activity(Some(start));
        assert!(!activity.is_idle(now, TIMEOUT));
        // Asleep: only the clock that counts sleep moves.
        reading.set(Some(start + TIMEOUT - Duration::from_millis(1)));
        assert!(!activity.is_idle(now, TIMEOUT));
        reading.set(Some(start + TIMEOUT));
        assert!(activity.is_idle(now, TIMEOUT));
        activity.touch(now);
        assert!(!activity.is_idle(now, TIMEOUT), "input starts both clocks again");
        // Awake, with the other clock standing still.
        assert!(activity.is_idle(now + TIMEOUT, TIMEOUT));
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-1] [FR-2]
    // @see docs/specs/230-session-safeguards/design.md [DES-OVR]
    #[test]
    fn an_unreadable_or_reversed_clock_counts_as_idle() {
        let start = Duration::from_secs(1_000);
        let (mut failed, reading, now) = activity(Some(start));
        reading.set(None);
        assert!(failed.is_idle(now, TIMEOUT), "unreadable now");
        failed.touch(now);
        reading.set(Some(start));
        assert!(failed.is_idle(now, TIMEOUT), "unreadable at the last input");
        failed.touch(now);
        assert!(!failed.is_idle(now, TIMEOUT), "readable again");
        reading.set(Some(start - Duration::from_secs(1)));
        assert!(failed.is_idle(now, TIMEOUT), "went back");
        assert!(activity(None).0.is_idle(now, TIMEOUT), "unreadable from the start");
    }

    #[test]
    fn without_a_clock_that_counts_sleep_the_instant_decides() {
        let now = Instant::now();
        let activity = Activity::new(now, None);
        assert!(!activity.is_idle(now + TIMEOUT - Duration::from_millis(1), TIMEOUT));
        assert!(activity.is_idle(now + TIMEOUT, TIMEOUT));
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-1] [FR-2]
    // @see docs/specs/230-session-safeguards/design.md [DES-OVR]
    #[test]
    fn a_held_key_counts_once() {
        let key = |name: &'static str| Keystroke::parse(name).expect("key");
        let mut keys = Keys::default();
        assert!(keys.types(), "text can arrive without a key");
        assert!(keys.pressed(&key("a")) && keys.types());
        for _ in 0..3 {
            assert!(!keys.pressed(&key("a")) && !keys.types(), "held down");
        }
        assert!(keys.pressed(&key("b")) && keys.types(), "another key");
        assert!(keys.pressed(&key("a")), "and back");
        keys.released();
        assert!(keys.pressed(&key("a")) && keys.types(), "pressed again");
        assert!(keys.pressed(&key("cmd-a")), "with a modifier it is another key");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_system_clock_is_readable_here() {
        let clock = system_sleep_clock().expect("a clock that counts sleep");
        let first = clock().expect("reading");
        assert!(clock().expect("reading") >= first);
    }
}
