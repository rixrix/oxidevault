//! Idle auto-lock timing.
//!
//! @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [FR-11]

use std::time::{Duration, Instant};

pub const IDLE_CHECK_EVERY: Duration = Duration::from_secs(10);

/// Tracks the last user input.
#[derive(Debug)]
pub struct Activity(Instant);

impl Activity {
    pub fn new(now: Instant) -> Self {
        Self(now)
    }
    pub fn touch(&mut self, now: Instant) {
        self.0 = now;
    }

    pub fn is_idle(&self, now: Instant, timeout: Duration) -> bool {
        now.duration_since(self.0) >= timeout
    }
}
