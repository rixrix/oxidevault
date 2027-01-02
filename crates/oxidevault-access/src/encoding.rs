//! Shared representations for local masking and desktop comparison.
// @see docs/specs/410-agent-tools/spec.md [FR-5]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]
// @see docs/specs/400-cli-and-terminal/spec.md [FR-6]
// @see docs/specs/400-cli-and-terminal/design.md [DES-MASK]

use std::fmt::Write as _;

use data_encoding::{BASE64, BASE64_NOPAD, BASE64URL, BASE64URL_NOPAD, HEXLOWER, HEXUPPER};
use zeroize::Zeroizing;

/// Which bytes a percent-encoder leaves as they are.
#[derive(Clone, Copy)]
enum Keep<'a> {
    /// The letters, the digits and these.
    Plain(&'a [u8]),
    /// The same, and a space is written as a plus sign, as in a submitted form.
    Form(&'a [u8]),
    /// Nothing: every byte is encoded.
    Nothing,
}

fn percent(value: &[u8], keep: Keep<'_>, upper: bool) -> Zeroizing<String> {
    let mut text = Zeroizing::new(String::with_capacity(value.len() * 3));
    for byte in value {
        let kept = match keep {
            Keep::Plain(kept) | Keep::Form(kept) => byte.is_ascii_alphanumeric() || kept.contains(byte),
            Keep::Nothing => false,
        };
        if kept {
            text.push(char::from(*byte));
        } else if *byte == b' ' && matches!(keep, Keep::Form(_)) {
            text.push('+');
        } else {
            // Writing to a string cannot fail.
            let _ = if upper {
                write!(text, "%{byte:02X}")
            } else {
                write!(text, "%{byte:02x}")
            };
        }
    }
    text
}

/// How one JSON encoder writes the inside of a string.
#[derive(Clone, Copy)]
struct Json<'a> {
    /// A slash is written with a backslash before it.
    slashes: bool,
    /// Characters outside ASCII are written as `\u` escapes, the default of several
    /// common encoders.
    ascii: bool,
    /// The letters of a `\u` escape are in upper case.
    upper: bool,
    /// Characters that are written as `\u` escapes as well, for use inside HTML.
    also: &'a str,
}

fn json(value: &str, style: Json<'_>) -> Zeroizing<String> {
    let Json {
        slashes,
        ascii,
        upper,
        also,
    } = style;
    let mut text = Zeroizing::new(String::with_capacity(value.len() * 6));
    for c in value.chars() {
        match c {
            c if also.contains(c) => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    let _ = if upper {
                        write!(text, "\\u{unit:04X}")
                    } else {
                        write!(text, "\\u{unit:04x}")
                    };
                }
            }
            '"' => text.push_str("\\\""),
            '\\' => text.push_str("\\\\"),
            '/' if slashes => text.push_str("\\/"),
            '\n' => text.push_str("\\n"),
            '\r' => text.push_str("\\r"),
            '\t' => text.push_str("\\t"),
            '\u{8}' => text.push_str("\\b"),
            '\u{c}' => text.push_str("\\f"),
            c if c < ' ' || (ascii && !c.is_ascii()) => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    let _ = if upper {
                        write!(text, "\\u{unit:04X}")
                    } else {
                        write!(text, "\\u{unit:04x}")
                    };
                }
            }
            c => text.push(c),
        }
    }
    text
}

/// Every character as a `\u` escape, which is valid inside a JSON string for any text.
fn json_all(value: &str, upper: bool) -> Zeroizing<String> {
    let mut text = Zeroizing::new(String::with_capacity(value.len() * 6));
    for unit in value.encode_utf16() {
        let _ = if upper {
            write!(text, "\\u{unit:04X}")
        } else {
            write!(text, "\\u{unit:04x}")
        };
    }
    text
}

// @see docs/specs/410-agent-tools/spec.md [FR-5]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]
// @see docs/specs/400-cli-and-terminal/spec.md [FR-6]
// @see docs/specs/400-cli-and-terminal/design.md [DES-MASK]
/// The value and every form of it that is masked. An empty value has none.
#[must_use]
pub fn forms(value: &str) -> Vec<Zeroizing<Vec<u8>>> {
    let bytes = value.as_bytes();
    if bytes.is_empty() {
        return Vec::new();
    }
    let mut forms = vec![Zeroizing::new(bytes.to_vec())];
    let mut add = |form: Zeroizing<Vec<u8>>| {
        if !forms.contains(&form) {
            forms.push(form);
        }
    };
    for encoding in [BASE64, BASE64_NOPAD, BASE64URL, BASE64URL_NOPAD, HEXLOWER, HEXUPPER] {
        add(Zeroizing::new(encoding.encode(bytes).into_bytes()));
    }
    // What common encoders leave alone: the unreserved set, the same with a slash, the set
    // of a browser's component encoder, and the two sets of form encoders. Then nothing.
    for keep in [
        Keep::Plain(b"-_.~"),
        Keep::Plain(b"-_.~/"),
        Keep::Plain(b"-_.!~*'()"),
        Keep::Form(b"-_.~"),
        Keep::Form(b"-_.*"),
        Keep::Nothing,
    ] {
        for upper in [true, false] {
            add(Zeroizing::new(percent(bytes, keep, upper).as_bytes().to_vec()));
        }
    }
    for upper in [true, false] {
        add(Zeroizing::new(json_all(value, upper).as_bytes().to_vec()));
    }
    let mut styles = Vec::with_capacity(10);
    for slashes in [false, true] {
        for ascii in [false, true] {
            for upper in [false, true] {
                styles.push(Json {
                    slashes,
                    ascii,
                    upper,
                    also: "",
                });
            }
        }
    }
    // Two encoders that escape for HTML by default: one in lower case that keeps other
    // characters, one in upper case that escapes them too.
    styles.push(Json {
        slashes: false,
        ascii: false,
        upper: false,
        also: "<>&\u{2028}\u{2029}",
    });
    styles.push(Json {
        slashes: false,
        ascii: true,
        upper: true,
        also: "<>&'\"+`",
    });
    for style in styles {
        add(Zeroizing::new(json(value, style).as_bytes().to_vec()));
    }
    forms
}
