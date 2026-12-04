//! Idle auto-lock timing.
//!
//! @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [FR-11]

use std::time::{Duration, Instant};

pub const IDLE_LOCK_AFTER: Duration = Duration::from_secs(5 * 60);
pub const IDLE_CHECK_EVERY: Duration = Duration::from_secs(10);

/// Tracks the last user input.
#[derive(Debug)]
pub struct Activity(Instant);

impl Default for Activity {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Activity {
    pub fn touch(&mut self) {
        self.0 = Instant::now();
    }

    pub fn is_idle(&self) -> bool {
        self.0.elapsed() >= IDLE_LOCK_AFTER
    }
}
