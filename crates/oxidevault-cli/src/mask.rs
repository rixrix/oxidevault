//! The filter that replaces bound values in a command's captured output.
//!
//! It knows each value and its whole-value base64, hexadecimal, percent-encoded and
//! JSON-escaped forms, and replaces an exact match with [`MARKER`]. For the last two it
//! knows what common encoders write and the text with every byte or character escaped. A
//! text that escapes some other choice of characters is not found. All forms are searched at
//! once with one automaton, so the time does not depend on how many there are or on how
//! often they repeat themselves. The depth of its state is the length of the longest tail
//! that could still begin a form: that tail, and nothing else, waits for the next read.
//!
//! This catches accidents. It is not a boundary: a value that is cut, wrapped, transformed
//! or part of a longer encoded text is not found.
//!
//! No type here implements `Debug`, and everything that holds a value is wiped on drop.
//!
//! @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-8] [NFR-1] [DES-LAUNCH] [DES-SEC]

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::Arc;

use data_encoding::{BASE64, BASE64_NOPAD, BASE64URL, BASE64URL_NOPAD, HEXLOWER, HEXUPPER};
use zeroize::Zeroizing;

/// Written in place of a value. It names no alias and gives no length.
pub(crate) const MARKER: &[u8] = b"[masked]";

/// The most that one read of a stream may hand to [`Filter::push`]. Buffers are sized for
/// it, so none of them grows and leaves an unwiped copy behind.
pub(crate) const CHUNK: usize = 64 * 1024;

const ROOT: u32 = 0;
const NONE: u32 = u32::MAX;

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

/// The value and every form of it that is masked. An empty value has none.
fn forms(value: &str) -> Vec<Zeroizing<Vec<u8>>> {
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

/// Every form of every value, as one automaton over bytes. State 0 is the root. A state
/// stands for a prefix of a form, and `fail` leads to the longest shorter one that ends
/// the same way.
pub(crate) struct Forms {
    /// The byte that leads to each state. Together these spell the values.
    byte: Zeroizing<Vec<u8>>,
    child: Vec<u32>,
    sibling: Vec<u32>,
    fail: Vec<u32>,
    depth: Vec<u32>,
    /// Length of the longest form that ends at the state, or 0.
    ends: Vec<u32>,
    /// The root's children by byte. Most bytes of ordinary output are decided here.
    first: Zeroizing<Vec<u32>>,
    longest: usize,
}

impl Forms {
    pub(crate) fn new<'a>(values: impl Iterator<Item = &'a str>) -> Self {
        let all: Vec<_> = values.flat_map(forms).collect();
        // Sized before any byte is stored, so the spelled values are never reallocated.
        let states = all.iter().map(|form| form.len()).sum::<usize>() + 1;
        let mut this = Self {
            byte: Zeroizing::new(Vec::with_capacity(states)),
            child: Vec::with_capacity(states),
            sibling: Vec::with_capacity(states),
            fail: Vec::with_capacity(states),
            depth: Vec::with_capacity(states),
            ends: Vec::with_capacity(states),
            first: Zeroizing::new(vec![ROOT; 256]),
            longest: all.iter().map(|form| form.len()).max().unwrap_or_default(),
        };
        this.state(0, 0);
        for form in &all {
            this.insert(form);
        }
        this.link();
        this
    }

    fn state(&mut self, byte: u8, depth: u32) -> u32 {
        // A message holds at most 64 KiB, so the states of all its forms fit easily.
        let id = u32::try_from(self.byte.len()).unwrap_or(NONE);
        self.byte.push(byte);
        self.child.push(NONE);
        self.sibling.push(NONE);
        self.fail.push(ROOT);
        self.depth.push(depth);
        self.ends.push(0);
        id
    }

    fn step(&self, state: u32, byte: u8) -> Option<u32> {
        if state == ROOT {
            let next = self.first[usize::from(byte)];
            return (next != ROOT).then_some(next);
        }
        let mut next = self.child[state as usize];
        while next != NONE {
            if self.byte[next as usize] == byte {
                return Some(next);
            }
            next = self.sibling[next as usize];
        }
        None
    }

    fn insert(&mut self, form: &[u8]) {
        let mut state = ROOT;
        for byte in form {
            state = match self.step(state, *byte) {
                Some(next) => next,
                None => {
                    let next = self.state(*byte, self.depth[state as usize] + 1);
                    self.sibling[next as usize] = self.child[state as usize];
                    self.child[state as usize] = next;
                    if state == ROOT {
                        self.first[usize::from(*byte)] = next;
                    }
                    next
                }
            };
        }
        self.ends[state as usize] = self.depth[state as usize];
    }

    /// Set every failure link, shortest prefixes first.
    fn link(&mut self) {
        let mut queue = VecDeque::from([ROOT]);
        while let Some(state) = queue.pop_front() {
            let mut next = self.child[state as usize];
            while next != NONE {
                let i = next as usize;
                if state != ROOT {
                    self.fail[i] = self.advance(self.fail[state as usize], self.byte[i]);
                }
                if self.ends[i] == 0 {
                    self.ends[i] = self.ends[self.fail[i] as usize];
                }
                queue.push_back(next);
                next = self.sibling[i];
            }
        }
    }

    /// The state after one more byte: the longest prefix of any form that ends here.
    fn advance(&self, mut state: u32, byte: u8) -> u32 {
        loop {
            if let Some(next) = self.step(state, byte) {
                return next;
            }
            if state == ROOT {
                return ROOT;
            }
            state = self.fail[state as usize];
        }
    }
}

/// The filter of one stream. What it writes does not depend on how the input was split.
pub(crate) struct Filter {
    forms: Arc<Forms>,
    state: u32,
    /// Bytes read since the start of the stream.
    read: u64,
    /// Bytes that are not decided yet. The last one is byte `read - 1` of the stream.
    held: Zeroizing<Vec<u8>>,
    /// Matches inside `held`, as stream positions, in order and not overlapping.
    matches: Vec<(u64, u64)>,
    /// End of the last match whose marker is written. A match that begins before it
    /// continues that one.
    covered: u64,
}

impl Filter {
    pub(crate) fn new(forms: Arc<Forms>) -> Self {
        let room = forms.longest + CHUNK;
        Self {
            forms,
            state: ROOT,
            read: 0,
            held: Zeroizing::new(Vec::with_capacity(room)),
            matches: Vec::new(),
            covered: 0,
        }
    }

    /// Take the next bytes of the stream and add to `out` everything that is decided.
    pub(crate) fn push(&mut self, input: &[u8], out: &mut Vec<u8>) {
        for chunk in input.chunks(CHUNK) {
            self.held.extend_from_slice(chunk);
            for byte in chunk {
                self.state = self.forms.advance(self.state, *byte);
                self.read += 1;
                let length = self.forms.ends[self.state as usize];
                if length > 0 {
                    self.found(self.read - u64::from(length), self.read);
                }
            }
            // No form that is still open can begin before this byte.
            let open = self.read - u64::from(self.forms.depth[self.state as usize]);
            self.settle(open, out);
        }
    }

    /// The stream ended. What is held began a form and did not complete it.
    pub(crate) fn finish(&mut self, out: &mut Vec<u8>) {
        self.settle(self.read, out);
        self.state = ROOT;
    }

    /// Add one match, joined with every match that it overlaps.
    fn found(&mut self, start: u64, end: u64) {
        while self.matches.last().is_some_and(|last| last.0 >= start) {
            self.matches.pop();
        }
        match self.matches.last_mut() {
            Some(last) if last.1 > start => last.1 = end,
            None if self.covered > start => self.covered = end,
            _ => self.matches.push((start, end)),
        }
    }

    /// Write everything before stream position `open`, and the marker of each match that
    /// begins there or earlier. No later match can begin before `open`.
    fn settle(&mut self, open: u64, out: &mut Vec<u8>) {
        let base = self.read - self.held.len() as u64;
        let at = |position: u64| usize::try_from(position - base).unwrap_or(usize::MAX);
        let mut done = base.max(self.covered);
        let mut settled = 0;
        for (start, end) in &self.matches {
            if *start > open {
                break;
            }
            out.extend_from_slice(&self.held[at(done)..at(*start)]);
            out.extend_from_slice(MARKER);
            (done, self.covered) = (*end, *end);
            settled += 1;
        }
        self.matches.drain(..settled);
        if done < open {
            out.extend_from_slice(&self.held[at(done)..at(open)]);
            done = open;
        }
        let gone = at(done);
        let left = self.held.len() - gone;
        self.held.copy_within(gone.., 0);
        self.held.truncate(left);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(values: &[&str]) -> Filter {
        Filter::new(Arc::new(Forms::new(values.iter().copied())))
    }

    fn whole(values: &[&str], parts: &[&[u8]]) -> String {
        let (mut filter, mut out) = (filter(values), Vec::new());
        for part in parts {
            filter.push(part, &mut out);
        }
        filter.finish(&mut out);
        String::from_utf8(out).expect("UTF-8")
    }

    // Has a slash, a plus, a quote, a space, a tilde and a character outside ASCII, so
    // that the forms differ from each other.
    const VALUE: &str = "synthetic/Va+lue \"9~\u{e9}?>";

    #[test]
    fn the_forms_are_those_other_encoders_write() {
        let all = forms(VALUE);
        let has = |text: &str| all.contains(&Zeroizing::new(text.as_bytes().to_vec()));
        for text in [
            VALUE,
            "c3ludGhldGljL1ZhK2x1ZSAiOX7DqT8+",
            "c3ludGhldGljL1ZhK2x1ZSAiOX7DqT8-",
            "73796e7468657469632f56612b6c75652022397ec3a93f3e",
            "73796E7468657469632F56612B6C75652022397EC3A93F3E",
            "synthetic%2FVa%2Blue%20%229~%C3%A9%3F%3E",
            "synthetic%2fVa%2blue%20%229~%c3%a9%3f%3e",
            "synthetic/Va%2Blue%20%229~%C3%A9%3F%3E",
            "synthetic/Va+lue \\\"9~\u{e9}?>",
            "synthetic\\/Va+lue \\\"9~\u{e9}?>",
            "synthetic/Va+lue \\\"9~\\u00e9?>",
        ] {
            assert!(has(text), "{text}");
        }
        assert!(forms("ab").contains(&Zeroizing::new(b"YWI=".to_vec())));
        assert!(forms("ab").contains(&Zeroizing::new(b"YWI".to_vec())));
        assert!(forms("a!b").contains(&Zeroizing::new(b"a!b".to_vec())));
        assert!(forms("a!b").contains(&Zeroizing::new(b"a%21b".to_vec())));
        assert!(forms("a\u{1f511}\n").contains(&Zeroizing::new(b"a\\ud83d\\udd11\\n".to_vec())));
    }

    #[test]
    fn every_form_is_masked_at_every_split() {
        for form in forms(VALUE) {
            let text = [b"before ", form.as_slice(), b" after"].concat();
            for split in 0..=text.len() {
                let (a, b) = text.split_at(split);
                assert_eq!(whole(&[VALUE], &[a, b]), "before [masked] after", "split at {split}");
            }
            let bytes: Vec<&[u8]> = text.chunks(1).collect();
            assert_eq!(whole(&[VALUE], &bytes), "before [masked] after");
        }
    }

    /// Each value with texts that other tools wrote, not `forms`: Python's `base64`,
    /// `urllib.parse` and `json`, and `od` piped through `sed`, which encodes every byte.
    const INDEPENDENT: &[(&str, &[&str])] = &[
        (
            "k3v9x2a-8hq1m4zt-w7",
            &[
                "azN2OXgyYS04aHExbTR6dC13Nw==",
                "azN2OXgyYS04aHExbTR6dC13Nw",
                "6b3376397832612d386871316d347a742d7737",
                "6B3376397832612D386871316D347A742D7737",
                "%6b%33%76%39%78%32%61%2d%38%68%71%31%6d%34%7a%74%2d%77%37",
                "%6B%33%76%39%78%32%61%2D%38%68%71%31%6D%34%7A%74%2D%77%37",
                "\\u006b\\u0033\\u0076\\u0039\\u0078\\u0032\\u0061\\u002d\\u0038\\u0068\\u0071\\u0031\\u006d\\u0034\\u007a\\u0074\\u002d\\u0077\\u0037",
                "\\u006B\\u0033\\u0076\\u0039\\u0078\\u0032\\u0061\\u002D\\u0038\\u0068\\u0071\\u0031\\u006D\\u0034\\u007A\\u0074\\u002D\\u0077\\u0037",
            ],
        ),
        (
            "syn/Va+l \"9~\u{e9}?",
            &[
                "c3luL1ZhK2wgIjl+w6k/",
                "c3luL1ZhK2wgIjl-w6k_",
                "73796e2f56612b6c2022397ec3a93f",
                "73796E2F56612B6C2022397EC3A93F",
                "syn%2FVa%2Bl%20%229~%C3%A9%3F",
                "syn/Va%2Bl%20%229~%C3%A9%3F",
                "syn%2FVa%2Bl+%229~%C3%A9%3F",
                "%73%79%6e%2f%56%61%2b%6c%20%22%39%7e%c3%a9%3f",
                "%73%79%6E%2F%56%61%2B%6C%20%22%39%7E%C3%A9%3F",
                "syn/Va+l \\\"9~\\u00e9?",
                "syn/Va+l \\\"9~\u{e9}?",
                "\\u0073\\u0079\\u006e\\u002f\\u0056\\u0061\\u002b\\u006c\\u0020\\u0022\\u0039\\u007e\\u00e9\\u003f",
                "\\u0073\\u0079\\u006E\\u002F\\u0056\\u0061\\u002B\\u006C\\u0020\\u0022\\u0039\\u007E\\u00E9\\u003F",
                // Python's `json` with the letters of each escape in upper case, as other
                // encoders write them, and Swift's `JSONSerialization`.
                "syn/Va+l \\\"9~\\u00E9?",
                "syn\\/Va+l \\\"9~\u{e9}?",
                "syn\\/Va+l \\\"9~\\u00E9?",
            ],
        ),
        (
            // A control character, which every encoder escapes, and three characters that
            // some escape for HTML.
            "ab\u{1f}<c>&\u{e9}/z",
            &[
                // Python's `json`, Node's `JSON.stringify` and Swift's `JSONSerialization`.
                "ab\\u001f<c>&\\u00e9/z",
                "ab\\u001f<c>&\u{e9}/z",
                "ab\\u001f<c>&\u{e9}\\/z",
                // The same three with upper-case letters in each escape.
                "ab\\u001F<c>&\\u00E9/z",
                "ab\\u001F<c>&\u{e9}/z",
                "ab\\u001F<c>&\u{e9}\\/z",
                "ab\\u001F<c>&\\u00E9\\/z",
                // As Go's `encoding/json` and .NET's `System.Text.Json` are documented to
                // write it. Neither was run here.
                "ab\\u001f\\u003cc\\u003e\\u0026\u{e9}/z",
                "ab\\u001F\\u003Cc\\u003E\\u0026\\u00E9/z",
            ],
        ),
    ];

    /// The expectations here are fixed texts. None is worked out by the code under test.
    #[test]
    fn encodings_written_by_other_tools_are_masked_at_every_split_and_at_the_end() {
        for (value, texts) in INDEPENDENT {
            let all: Vec<&str> = texts.iter().copied().chain([*value]).collect();
            for text in &all {
                // In the middle of the stream, as all of it, and as its end.
                for (before, after) in [("before ", " after"), ("", ""), ("x", "")] {
                    let stream = [before, text, after].concat();
                    let expected = format!("{before}[masked]{after}");
                    for split in 0..=stream.len() {
                        let (a, b) = stream.as_bytes().split_at(split);
                        assert_eq!(whole(&[value], &[a, b]), expected, "{text} split at {split}");
                    }
                    let bytes: Vec<&[u8]> = stream.as_bytes().chunks(1).collect();
                    assert_eq!(whole(&[value], &bytes), expected, "{text} byte by byte");
                }
                // A stream that ends one byte short holds no whole form, unless a shorter
                // one is inside it. It is written as it is.
                let cut = &text.as_bytes()[..text.len() - 1];
                let inside = |form: &&str| cut.windows(form.len()).any(|part| part == form.as_bytes());
                if !all.iter().any(inside) {
                    let (mut filter, mut out) = (filter(&[value]), Vec::new());
                    filter.push(cut, &mut out);
                    filter.finish(&mut out);
                    assert_eq!(out, cut, "{text} cut short");
                }
            }
        }
    }

    #[test]
    fn overlapping_values_are_masked_together_and_neighbours_apart() {
        for (values, text, expected) in [
            (&["abcdef", "defghi"][..], "xabcdefghix", "x[masked]x"),
            // The longer value begins before a shorter one that was found first.
            (&["cdXY", "abcdXYZW"], "-abcdXYZW-", "-[masked]-"),
            (&["cdXY", "abcdXYZW"], "-abcdXYZ-", "-ab[masked]Z-"),
            (&["bcd", "abcdef", "efgh"], "-abcdefgh-", "-[masked]-"),
            (&["secret"], "secretsecret", "[masked][masked]"),
            (&["aaaa"], "aaaaaaa-aaa", "[masked]-aaa"),
        ] {
            for split in 0..=text.len() {
                let (a, b) = text.as_bytes().split_at(split);
                assert_eq!(whole(values, &[a, b]), expected, "{text} at {split}");
            }
        }
    }

    #[test]
    fn only_a_tail_that_could_begin_a_form_waits() {
        let mut filter = filter(&["secret-value"]);
        let mut out = Vec::new();
        filter.push(b"Continue? ", &mut out);
        assert_eq!(out, b"Continue? ");
        filter.push(b"the secr", &mut out);
        assert_eq!(out, b"Continue? the ");
        filter.push(b"etary", &mut out);
        assert_eq!(out, b"Continue? the secretary");
        filter.push(b" secret-value", &mut out);
        // The marker is written with the last byte of the value, not at the next read.
        assert_eq!(out, b"Continue? the secretary [masked]");
        filter.push(b"secret", &mut out);
        filter.finish(&mut out);
        assert_eq!(out, b"Continue? the secretary [masked]secret");
    }

    #[test]
    fn an_empty_value_masks_nothing_and_does_not_stop_the_filter() {
        assert_eq!(whole(&[""], &[b"plain ", b"text"]), "plain text");
        assert_eq!(whole(&["", "key"], &[b"plain key"]), "plain [masked]");
        assert_eq!(whole(&[], &[b"plain"]), "plain");
        assert_eq!(whole(&["x"], &[b"axxb"]), "a[masked][masked]b");
    }

    /// A plain search, to compare the automaton with: mark every byte of every match.
    fn reference(values: &[&str], text: &[u8]) -> Vec<u8> {
        let mut spans: Vec<(usize, usize)> = values
            .iter()
            .flat_map(|value| forms(value))
            .flat_map(|form| {
                (0..text.len())
                    .filter(|i| text[*i..].starts_with(&form))
                    .map(|i| (i, i + form.len()))
                    .collect::<Vec<_>>()
            })
            .collect();
        spans.sort_unstable();
        let (mut out, mut done, mut i) = (Vec::new(), 0, 0);
        while i < spans.len() {
            let (start, mut end) = spans[i];
            while i < spans.len() && (spans[i].0 < end || spans[i].0 == start) {
                end = end.max(spans[i].1);
                i += 1;
            }
            out.extend_from_slice(&text[done..start]);
            out.extend_from_slice(MARKER);
            done = end;
        }
        out.extend_from_slice(&text[done..]);
        out
    }

    #[test]
    fn the_result_equals_a_plain_search_for_any_text_and_split() {
        // A small alphabet makes partial, nested and overlapping matches common. The
        // generator is fixed, so a failure repeats.
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |bound: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed % bound).expect("small")
        };
        for round in 0..4_000 {
            let values: Vec<String> = (0..=next(4))
                .map(|_| (0..next(6)).map(|_| char::from(b"ab1"[next(3)])).collect())
                .collect();
            let values: Vec<&str> = values.iter().map(String::as_str).collect();
            let text: Vec<u8> = (0..next(60)).map(|_| b"ab16"[next(4)]).collect();
            let (mut filter, mut out, mut rest) = (filter(&values), Vec::new(), text.as_slice());
            while !rest.is_empty() {
                let (part, after) = rest.split_at(1 + next(rest.len() as u64));
                filter.push(part, &mut out);
                rest = after;
            }
            filter.finish(&mut out);
            assert_eq!(out, reference(&values, &text), "round {round}: {values:?} in {text:?}");
        }
    }

    /// E5. Run with `--release` and `--nocapture` for the time that the journal records.
    #[test]
    fn a_long_stream_does_not_grow_the_buffers() {
        // The most keys one release may carry, and a value that nearly repeats itself.
        let mut values: Vec<String> = (0..127)
            .map(|i| format!("synthetic-value-{i:03}/{}", "xy".repeat(20)))
            .collect();
        values.push("a".repeat(4_096));
        let megabytes = if cfg!(debug_assertions) { 4 } else { 100 };
        let mut line = b"2026-12-22 synthetic-value-1 ordinary output line 0123456789abcdef\n".repeat(900);
        line.extend_from_slice(values[5].as_bytes());
        line.resize(CHUNK, b'a');
        let mut filter = filter(&values.iter().map(String::as_str).collect::<Vec<_>>());
        let room = filter.held.capacity();
        let mut out = Vec::with_capacity(2 * CHUNK);
        let start = std::time::Instant::now();
        let mut markers = 0;
        for _ in 0..megabytes * 16 {
            out.clear();
            filter.push(&line, &mut out);
            markers += out.windows(MARKER.len()).filter(|w| *w == MARKER).count();
        }
        let took = start.elapsed();
        assert_eq!(filter.held.capacity(), room, "the held buffer never grows");
        assert!(filter.matches.is_empty());
        assert!(markers >= megabytes * 16);
        println!("{megabytes} MB in {took:?}, {} states", filter.forms.byte.len());
    }
}
