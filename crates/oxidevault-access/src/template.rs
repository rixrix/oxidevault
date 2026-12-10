//! Bounded parser for the project-local `.env.oxidevault` file.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-2] [DES-TEMPLATE]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{self, Read};

use thiserror::Error;
use zeroize::Zeroizing;

/// Maximum input size, including comments and line endings.
pub const MAX_BYTES: usize = 65_536;
/// Maximum number of environment assignments in one file.
pub const MAX_KEYS: usize = 128;

/// Literal values may have been pasted into a file accidentally. Never format their contents.
pub enum Value {
    Literal(Zeroizing<String>),
    Alias(String),
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Literal(_) => f.write_str("Literal([redacted])"),
            Self::Alias(name) => f.debug_tuple("Alias").field(name).finish(),
        }
    }
}

#[derive(Debug)]
pub struct Template {
    entries: BTreeMap<String, Value>,
}

/// Diagnostics carry a bounded valid key name or a line number, never source text.
#[derive(Debug, Error)]
pub enum TemplateError {
    #[error("could not read project template")]
    Read(#[source] io::Error),
    #[error("project template exceeds 64 KiB")]
    TooLarge,
    #[error("project template must be UTF-8")]
    Encoding,
    #[error("line {line}: {reason}")]
    Line { line: usize, reason: &'static str },
    #[error("line {line}, key {key}: {reason}")]
    Key {
        line: usize,
        key: String,
        reason: &'static str,
    },
}

fn identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b == b'_' || b.is_ascii_alphabetic())
        && bytes.all(|b| b == b'_' || b.is_ascii_alphanumeric())
}

impl Template {
    /// Read a bounded byte stream. The reader is never asked for more than one extra byte.
    ///
    /// # Errors
    /// Rejects unreadable, oversized, non-UTF-8 or malformed templates.
    pub fn read(reader: impl Read) -> Result<Self, TemplateError> {
        let mut bytes = Zeroizing::new(Vec::new());
        reader
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(TemplateError::Read)?;
        if bytes.len() > MAX_BYTES {
            return Err(TemplateError::TooLarge);
        }
        Self::parse(std::str::from_utf8(&bytes).map_err(|_| TemplateError::Encoding)?)
    }

    /// Parse without expanding or resolving any secret.
    ///
    /// # Errors
    /// Returns the first invalid declaration or size violation.
    pub fn parse(input: &str) -> Result<Self, TemplateError> {
        if input.len() > MAX_BYTES {
            return Err(TemplateError::TooLarge);
        }
        let mut entries = BTreeMap::new();
        #[cfg(windows)]
        let mut folded = BTreeSet::new();
        for (index, text) in input.lines().enumerate() {
            let line = index + 1;
            if text.contains('\0') || text.contains('\r') {
                return Err(TemplateError::Line {
                    line,
                    reason: "unexpected control character",
                });
            }
            if text.trim().is_empty() || text.trim_start().starts_with('#') {
                continue;
            }
            let Some((key, raw)) = text.split_once('=') else {
                return Err(TemplateError::Line {
                    line,
                    reason: "expected KEY=value",
                });
            };
            if !identifier(key) {
                return Err(TemplateError::Line {
                    line,
                    reason: "invalid environment key",
                });
            }
            let error = |reason| TemplateError::Key {
                line,
                key: key.chars().take(80).collect(),
                reason,
            };
            if entries.contains_key(key) {
                return Err(error("duplicate key"));
            }
            #[cfg(windows)]
            if !folded.insert(key.to_ascii_uppercase()) {
                return Err(error("case-insensitive environment key collision"));
            }
            if entries.len() == MAX_KEYS {
                return Err(error("more than 128 assignments"));
            }
            let value = if raw.contains("{{") || raw.contains("}}") {
                let alias = raw
                    .strip_prefix("{{")
                    .and_then(|s| s.strip_suffix("}}"))
                    .filter(|s| identifier(s));
                Value::Alias(alias.ok_or_else(|| error("expected a whole-value alias"))?.to_owned())
            } else {
                Value::Literal(Zeroizing::new(raw.to_owned()))
            };
            entries.insert(key.to_owned(), value);
        }
        Ok(Self { entries })
    }

    /// Unique, case-sensitive aliases in stable display order.
    pub fn aliases(&self) -> BTreeSet<&str> {
        self.entries
            .values()
            .filter_map(|value| match value {
                Value::Alias(name) => Some(name.as_str()),
                Value::Literal(_) => None,
            })
            .collect()
    }

    /// Parsed project declarations for the desktop's independently prepared launch plan.
    pub fn entries(&self) -> &BTreeMap<String, Value> {
        &self.entries
    }
}

/// Environment overrides that may redirect executable or library loading.
pub fn forbidden_key(key: &str) -> bool {
    #[cfg(windows)]
    let folded = key.to_ascii_uppercase();
    #[cfg(windows)]
    let key = folded.as_str();
    matches!(key, "PATH" | "LD_PRELOAD" | "LD_LIBRARY_PATH")
        || key.starts_with("DYLD_")
        || (cfg!(windows) && matches!(key, "SYSTEMROOT" | "PATHEXT" | "COMSPEC"))
}
