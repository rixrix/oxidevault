//! Read a single proposed command without invoking a shell or opening a client.
// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]

use std::io::{self, Read as _};

use oxidevault_access::matchers::{self, Finding};
use zeroize::Zeroizing;

const LIMIT: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Clean,
    Found(Finding),
    Uncheckable,
}

// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]
/// Even a terminal may deliver a multiline paste. Require EOF before declaring
/// the first line clean, and stop at the first byte past the limit.
pub(crate) fn read() -> Outcome {
    read_bounded(LIMIT).map_or(Outcome::Uncheckable, |bytes| check(&bytes))
}

pub(super) fn read_bounded(limit: usize) -> Option<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(limit + 1));
    io::stdin()
        .lock()
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= limit).then_some(bytes)
}

// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]
pub(super) fn check(bytes: &[u8]) -> Outcome {
    if bytes.len() > LIMIT {
        return Outcome::Uncheckable;
    }
    let Ok(line) = std::str::from_utf8(bytes) else {
        return Outcome::Uncheckable;
    };
    let line = line
        .strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(line);
    if line.chars().any(|c| c.is_control() && c != '\t') {
        return Outcome::Uncheckable;
    }
    let mut buffer = Zeroizing::new(String::with_capacity(line.len()));
    if !split(line, &mut buffer) {
        return Outcome::Uncheckable;
    }
    let words: Vec<_> = buffer.split('\0').collect();
    if words[0].is_empty() {
        return Outcome::Uncheckable;
    }
    matchers::find(&words).map_or(Outcome::Clean, Outcome::Found)
}

/// Keep word boundaries in one preallocated, wiped buffer. An input NUL was
/// already rejected. Shell operators and substitutions are outside this grammar.
fn split(line: &str, buffer: &mut String) -> bool {
    // Control bytes were already rejected. Preserve the distinction between a
    // literal dollar and a reference without allocating a copy of each word.
    let quoted = |c| if c == '$' { '\x01' } else { c };
    let mut quote = None;
    let mut between = true;
    let mut started = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if quote.is_none() && matches!(c, ' ' | '\t') {
            between = true;
            continue;
        }
        if between && started {
            buffer.push('\0');
        }
        started = true;
        between = false;
        if quote == Some(c) {
            quote = None;
        } else if quote == Some('\'') {
            buffer.push(quoted(c));
        } else if c == '\\' {
            let Some(next) = chars.next() else { return false };
            if quote == Some('"') && !matches!(next, '"' | '\\' | '$' | '`') {
                buffer.push('\\');
            }
            buffer.push(quoted(next));
        } else if c == '$' && chars.peek() == Some(&'{') {
            // Only a simple parameter name is supported inside braces.
            chars.next();
            buffer.push_str("${");
            let mut first = true;
            loop {
                match chars.next() {
                    Some('}') if !first => break,
                    Some(ch) if ch == '_' || ch.is_ascii_alphabetic() || (!first && ch.is_ascii_digit()) => {
                        buffer.push(ch);
                        first = false;
                    }
                    _ => return false,
                }
            }
            buffer.push('}');
        } else if quote.is_none() && matches!(c, '\'' | '"') {
            quote = Some(c);
        } else if c == '`'
            || (c == '$' && chars.peek() == Some(&'('))
            || (quote.is_none() && matches!(c, ';' | '&' | '|' | '<' | '>' | '(' | ')'))
        {
            return false;
        } else {
            buffer.push(c);
        }
    }
    quote.is_none()
}
