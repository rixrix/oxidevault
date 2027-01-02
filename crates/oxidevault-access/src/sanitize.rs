//! Plain text suitable for a single terminal cell. Never interpret external ANSI sequences.
// @see docs/specs/300-local-access/spec.md [FR-4] [NFR-1]
// @see docs/specs/300-local-access/design.md [DES-STATUS]

// @see docs/specs/300-local-access/spec.md [FR-4] [NFR-1]
// @see docs/specs/300-local-access/design.md [DES-STATUS]
#[must_use]
pub fn single_line(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(mut c) = chars.next() {
        if c == '\x1b' {
            c = match chars.next() {
                Some('[') => '\u{9b}',
                Some(']' | 'P' | 'X' | '^' | '_') => '\u{9d}',
                _ => continue,
            };
        }
        match c {
            '\u{9b}' => {
                let _ = chars.find(|v| ('@'..='~').contains(v));
            }
            '\u{90}' | '\u{98}' | '\u{9d}'..='\u{9f}' => {
                while let Some(v) = chars.next() {
                    if matches!(v, '\x07' | '\u{9c}') || (v == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' => {}
            _ if c.is_control() => {}
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strips_sequences_and_embedded_direction_changes() {
        assert_eq!(single_line("a\x1b]0;title\x07b\x1b[2Jc\r\n\u{202e}d"), "abcd");
    }
}
