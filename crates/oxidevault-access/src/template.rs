//! Bounded parser for the project-local `.env.oxidevault` file, and the naming rule
//! for its per-environment variants.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-2] [DES-TEMPLATE]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::Path;

use thiserror::Error;
use zeroize::Zeroizing;

/// Maximum input size, including comments and line endings.
pub const MAX_BYTES: usize = 65_536;
/// Maximum number of environment assignments in one file.
pub const MAX_KEYS: usize = 128;

/// File name of the default project template.
pub const FILE_NAME: &str = ".env.oxidevault";
/// Longest accepted environment name, in bytes.
pub const MAX_ENVIRONMENT: usize = 32;

/// Whether `name` is an environment name: 1 to 32 lowercase ASCII letters, digits, `-`
/// and `_`, starting with a letter or digit.
///
/// The name becomes part of a file name. The pattern has no separator, dot, control
/// character or non-ASCII text, so a valid name cannot select a file outside the project
/// folder. Check a name with this function before it reaches a path, a request or a store.
pub fn valid_environment(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= MAX_ENVIRONMENT
        && bytes
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Longest accepted client label, in bytes.
pub const MAX_CLIENT_LABEL: usize = MAX_ENVIRONMENT;

/// Whether `label` names a paired client: the grammar of [`valid_environment`], so 1 to
/// 32 lowercase ASCII letters, digits, `-` and `_`, starting with a letter or digit.
///
/// A terminal session chooses its label, and the label names that session's credential
/// file and is shown on the approval card. The grammar has no separator, dot, control
/// character, format mark or non-ASCII text, so a valid label cannot select another file
/// and cannot read differently from its bytes. This is the only check for a label: the
/// client applies it before pairing, and the protocol applies it to every `pair_begin`.
pub fn valid_client_label(label: &str) -> bool {
    valid_environment(label)
}

/// Template file name for an environment: `.env.oxidevault` when absent, otherwise
/// `.env.oxidevault.<name>`. Returns `None` for an invalid name, so a caller cannot
/// build a path from one.
pub fn file_name(environment: Option<&str>) -> Option<String> {
    match environment {
        None => Some(FILE_NAME.to_owned()),
        Some(name) if valid_environment(name) => Some(format!("{FILE_NAME}.{name}")),
        Some(_) => None,
    }
}

/// Open a project template without following the final link or waiting on a FIFO.
/// The caller must still bound the read because a regular file can grow after open.
///
/// # Errors
/// Returns an I/O error for a missing, unreadable or non-regular file.
pub fn open_file(path: &Path) -> io::Result<File> {
    let regular = |metadata: fs::Metadata| {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt as _;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
        }
        #[cfg(not(windows))]
        {
            metadata.is_file()
        }
    };
    if !regular(fs::symlink_metadata(path)?) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK | nix::libc::O_NOCTTY);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    if !regular(file.metadata()?) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}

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

/// Whether a declaration key or vault alias uses the template's ASCII identifier grammar.
/// The complete template or protocol frame supplies the size bound.
#[must_use]
pub fn valid_identifier(name: &str) -> bool {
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
    /// Returns the first invalid declaration, reserved key ([`forbidden_key`]) or size
    /// violation.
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
            if !valid_identifier(key) {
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
            if forbidden_key(key) {
                return Err(error("reserved environment key"));
            }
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
                    .filter(|s| valid_identifier(s));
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

/// Names a template may not set, compared without regard to ASCII case.
const RESERVED: [&str; 9] = [
    "PATH",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "NODE_OPTIONS",
    "BASH_ENV",
    "ENV",
    "PYTHONPATH",
    "PYTHONSTARTUP",
    "GIT_SSH_COMMAND",
];
/// Every key with this prefix is reserved, compared without regard to ASCII case.
const RESERVED_PREFIX: &str = "DYLD_";
/// Also reserved where the platform itself reads them.
const RESERVED_WINDOWS: [&str; 3] = ["SystemRoot", "PATHEXT", "ComSpec"];

/// Whether a template may not set `key`, because the key redirects how a program, a
/// library or an interpreter's startup code is found.
///
/// Reserved: `PATH`, `LD_PRELOAD`, `LD_LIBRARY_PATH`, `NODE_OPTIONS`, `BASH_ENV`, `ENV`,
/// `PYTHONPATH`, `PYTHONSTARTUP`, `GIT_SSH_COMMAND` and every key that starts with
/// `DYLD_`. On Windows also `SystemRoot`, `PATHEXT` and `ComSpec`.
///
/// The comparison ignores ASCII case on every platform. Windows treats `Path` and `PATH`
/// as one variable. macOS and Linux treat them as two, but a template has no need for a
/// case variant of a reserved name, and a tool that folds case would read it as the
/// reserved one. Only the exact name or prefix matches: `MY_PATH`, `PATH_INFO`,
/// `ENVIRONMENT` and `XDYLD_A` stay allowed.
///
/// [`Template::parse`] applies this rule to every key, so each reader of a template
/// refuses a reserved key before it prompts for or looks up a value.
pub fn forbidden_key(key: &str) -> bool {
    let prefixed = key
        .get(..RESERVED_PREFIX.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(RESERVED_PREFIX));
    prefixed
        || RESERVED.iter().any(|name| key.eq_ignore_ascii_case(name))
        || (cfg!(windows) && RESERVED_WINDOWS.iter().any(|name| key.eq_ignore_ascii_case(name)))
}
