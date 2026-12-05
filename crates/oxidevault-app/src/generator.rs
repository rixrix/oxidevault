//! Password generator: length and character classes, using the OS-seeded secure RNG from the
//! `rand` crate (no home-made randomness).
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-14] [DES-SEC]

use rand::Rng as _;
use rand::seq::SliceRandom as _;

pub const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
pub const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
pub const DIGITS: &str = "0123456789";
pub const SYMBOLS: &str = "!@#$%^&*()-_=+[]{};:,.<>?/~";

pub const MIN_LENGTH: usize = 4;
pub const MAX_LENGTH: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeneratorOptions {
    pub length: usize,
    pub lower: bool,
    pub upper: bool,
    pub digits: bool,
    pub symbols: bool,
}

impl Default for GeneratorOptions {
    fn default() -> Self {
        Self {
            length: 20,
            lower: true,
            upper: true,
            digits: true,
            symbols: true,
        }
    }
}

impl GeneratorOptions {
    fn classes(&self) -> Vec<&'static str> {
        [
            (self.lower, LOWER),
            (self.upper, UPPER),
            (self.digits, DIGITS),
            (self.symbols, SYMBOLS),
        ]
        .into_iter()
        .filter_map(|(on, set)| on.then_some(set))
        .collect()
    }
}

/// A random password of `options.length` (clamped to 4..=128) with at least one character from
/// every selected class. `None` if no class is selected.
pub fn generate(options: &GeneratorOptions) -> Option<String> {
    let classes = options.classes();
    if classes.is_empty() {
        return None;
    }
    let length = options.length.clamp(MIN_LENGTH, MAX_LENGTH);
    let mut rng = rand::rng();
    let all: Vec<char> = classes.iter().flat_map(|c| c.chars()).collect();
    let mut chars: Vec<char> = classes
        .iter()
        .map(|class| {
            let set: Vec<char> = class.chars().collect();
            set[rng.random_range(0..set.len())]
        })
        .collect();
    while chars.len() < length {
        chars.push(all[rng.random_range(0..all.len())]);
    }
    chars.shuffle(&mut rng);
    Some(chars.into_iter().collect())
}
