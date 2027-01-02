//! Password generator: random characters or a passphrase of random words, plus an entropy
//! estimate. Randomness comes from the OS-seeded secure RNG of the `rand` crate (no home-made
//! randomness).
//!
//! The passphrase words are `assets/passphrase-words.txt`: a list of common short English words
//! written for this project (not taken from another list), free to use under the project's
//! licence. Each word is drawn uniformly and independently, so a passphrase of `n` words carries
//! `n * log2(list size)` bits; capitalising and the separator are fixed choices and add nothing.
//!
//! @see docs/specs/130-generation-and-totp/spec.md [FR-1]
//! @see docs/specs/130-generation-and-totp/design.md [DES-OVR]

use std::sync::LazyLock;

use rand::Rng as _;
use rand::seq::SliceRandom as _;

pub const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
pub const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
pub const DIGITS: &str = "0123456789";
pub const SYMBOLS: &str = "!@#$%^&*()-_=+[]{};:,.<>?/~";
/// Characters that are easy to mistake for each other in many fonts.
pub const LOOKALIKES: &str = "Il1|O0";

pub const MIN_LENGTH: usize = 4;
pub const MAX_LENGTH: usize = 128;
pub const MIN_WORDS: usize = 3;
pub const MAX_WORDS: usize = 12;

static WORDS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    include_str!("../assets/passphrase-words.txt")
        .lines()
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .collect()
});

/// The bundled word list.
pub fn word_list() -> &'static [&'static str] {
    &WORDS
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeneratorOptions {
    pub length: usize,
    pub lower: bool,
    pub upper: bool,
    pub digits: bool,
    pub symbols: bool,
    /// Leave out characters that look alike (`I l 1 | O 0`).
    pub exclude_lookalikes: bool,
}

impl Default for GeneratorOptions {
    fn default() -> Self {
        Self {
            length: 20,
            lower: true,
            upper: true,
            digits: true,
            symbols: true,
            exclude_lookalikes: false,
        }
    }
}

impl GeneratorOptions {
    /// The selected character sets, minus look-alikes if asked.
    fn classes(&self) -> Vec<Vec<char>> {
        [
            (self.lower, LOWER),
            (self.upper, UPPER),
            (self.digits, DIGITS),
            (self.symbols, SYMBOLS),
        ]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, set)| {
            set.chars()
                .filter(|c| !(self.exclude_lookalikes && LOOKALIKES.contains(*c)))
                .collect::<Vec<char>>()
        })
        .filter(|set| !set.is_empty())
        .collect()
    }

    /// Estimated entropy in bits of a password made with these options, or `None` if no
    /// character class is selected. Counts the pool size per position; the "at least one of
    /// each class" rule is ignored (it costs well under a bit).
    pub fn entropy_bits(&self) -> Option<f64> {
        let classes = self.classes();
        let pool: usize = classes.iter().map(Vec::len).sum();
        (pool > 0).then(|| self.length.clamp(MIN_LENGTH, MAX_LENGTH) as f64 * (pool as f64).log2())
    }
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-1]
// @see docs/specs/130-generation-and-totp/design.md [DES-OVR]
/// A random password of `options.length` (clamped to 4..=128) with at least one character from
/// every selected class. `None` if no class is selected.
pub fn generate(options: &GeneratorOptions) -> Option<String> {
    let classes = options.classes();
    if classes.is_empty() {
        return None;
    }
    let length = options.length.clamp(MIN_LENGTH, MAX_LENGTH);
    let mut rng = rand::rng();
    let all: Vec<char> = classes.iter().flatten().copied().collect();
    let mut chars: Vec<char> = classes.iter().map(|set| set[rng.random_range(0..set.len())]).collect();
    while chars.len() < length {
        chars.push(all[rng.random_range(0..all.len())]);
    }
    chars.shuffle(&mut rng);
    Some(chars.into_iter().collect())
}

/// What a passphrase is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassphraseOptions {
    pub words: usize,
    /// Put between words; may be empty or several characters.
    pub separator: String,
    /// Start every word with a capital letter.
    pub capitalise: bool,
}

impl Default for PassphraseOptions {
    fn default() -> Self {
        Self {
            words: 6,
            separator: "-".into(),
            capitalise: false,
        }
    }
}

impl PassphraseOptions {
    fn word_count(&self) -> usize {
        self.words.clamp(MIN_WORDS, MAX_WORDS)
    }

    /// Entropy in bits: every word is an independent uniform pick from the list.
    pub fn entropy_bits(&self) -> f64 {
        self.word_count() as f64 * (word_list().len() as f64).log2()
    }
}

/// Bits of entropy each passphrase word adds (log2 of the list size).
pub fn bits_per_word() -> f64 {
    (word_list().len() as f64).log2()
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-1]
// @see docs/specs/130-generation-and-totp/design.md [DES-OVR]
/// A passphrase of `options.words` (clamped to 3..=12) random words.
pub fn generate_passphrase(options: &PassphraseOptions) -> String {
    let words = word_list();
    let mut rng = rand::rng();
    let picked: Vec<String> = (0..options.word_count())
        .map(|_| {
            let word = words[rng.random_range(0..words.len())];
            if options.capitalise {
                capitalised(word)
            } else {
                word.to_string()
            }
        })
        .collect();
    picked.join(&options.separator)
}

fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A plain-word rating of an entropy estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strength {
    Weak,
    Fair,
    Strong,
    Excellent,
}

impl Strength {
    /// Below 40 bits is Weak, below 60 Fair, below 90 Strong, otherwise Excellent.
    pub fn from_bits(bits: f64) -> Self {
        if bits < 40. {
            Self::Weak
        } else if bits < 60. {
            Self::Fair
        } else if bits < 90. {
            Self::Strong
        } else {
            Self::Excellent
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Weak => "Weak",
            Self::Fair => "Fair",
            Self::Strong => "Strong",
            Self::Excellent => "Excellent",
        }
    }

    /// How many of the four bar segments to fill.
    pub fn segments(self) -> usize {
        match self {
            Self::Weak => 1,
            Self::Fair => 2,
            Self::Strong => 3,
            Self::Excellent => 4,
        }
    }
}
