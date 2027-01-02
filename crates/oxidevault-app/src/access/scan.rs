//! One approved project scan. Only the receipt crosses the desktop boundary.
// @see docs/specs/320-approvals/spec.md [FR-6] [NFR-1]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
// @see docs/specs/410-agent-tools/spec.md [FR-5]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]

use std::collections::{BTreeSet, VecDeque};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path};
use std::sync::atomic::{AtomicBool, Ordering};

use nix::errno::Errno;
use nix::fcntl::{AtFlags, OFlag, openat};
use nix::sys::stat::{Mode, SFlag, fstatat};
use oxidevault_access::encoding::forms;
use oxidevault_access::protocol::{
    Code, MAX_SCAN_BYTES, ResultBody, SkipReason, SkippedFile, valid_relative_path, valid_scan_paths,
};
use zeroize::Zeroizing;

pub(super) const MIN_BYTES: usize = 20;
pub(super) const MAX_VALUE_BYTES: usize = 65_536;
const CHUNK: usize = 64 * 1024;
const MAX_HITS: usize = 256;

#[derive(Clone, Default)]
pub(super) struct Report {
    pub(super) hits: Vec<Hit>,
    pub(super) truncated: bool,
}

#[derive(Clone)]
pub(super) struct Hit {
    pub(super) path: String,
    pub(super) line: usize,
    pub(super) alias: String,
}

fn check(cancelled: &AtomicBool) -> Result<(), Code> {
    if cancelled.load(Ordering::Acquire) {
        return Err(Code::Cancelled);
    }
    Ok(())
}

// @see docs/specs/320-approvals/spec.md [FR-6] [NFR-1]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
/// Compare all regular files as bytes, including non-UTF-8 input. Keep a file's hits
/// private until its entire read succeeds. Cancellation and overflow discard the report.
pub(super) fn run(
    project: &Path,
    project_id: (u64, u64),
    paths: &[String],
    values: &[(String, Zeroizing<String>)],
    cancelled: &AtomicBool,
) -> Result<(ResultBody, Report), Code> {
    check(cancelled)?;
    if !valid_scan_paths(paths) {
        return Err(Code::InvalidRequest);
    }
    let root = open_project(project, project_id)?;
    let matcher = Matcher::new(values, cancelled)?;
    let mut budget = MAX_SCAN_BYTES;
    let mut report = Report::default();
    let mut examined = 0;
    let mut skipped = Vec::new();
    for path in paths {
        check(cancelled)?;
        let mut file = match open_file(&root, path) {
            Ok(file) => file,
            Err(reason) => {
                skipped.push(SkippedFile {
                    path: path.clone(),
                    reason,
                });
                continue;
            }
        };
        let rows = match read_file(&mut file, &matcher, &mut budget, cancelled) {
            Ok(rows) => rows,
            Err(Code::Incomplete) => {
                skipped.push(SkippedFile {
                    path: path.clone(),
                    reason: SkipReason::Unreadable,
                });
                continue;
            }
            Err(code) => return Err(code),
        };
        examined += 1;
        for (line, alias) in rows {
            if report.hits.len() == MAX_HITS {
                report.truncated = true;
                break;
            }
            report.hits.push(Hit {
                path: matcher.label(path),
                line,
                alias: matcher.label(&values[alias].0),
            });
        }
    }
    check(cancelled)?;
    let not_compared = values.iter().any(|(_, value)| value.len() < MIN_BYTES);
    Ok((
        ResultBody::Scanned {
            examined,
            skipped,
            not_compared,
        },
        report,
    ))
}

fn open_flags() -> OFlag {
    OFlag::O_RDONLY | OFlag::O_CLOEXEC | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_NOCTTY
}

// Walk even the canonical project path by handle. Recheck the identity on the
// descriptor we keep, so renaming the project cannot redirect subsequent reads.
fn open_project(project: &Path, id: (u64, u64)) -> Result<File, Code> {
    let mut components = project.components();
    if components.next() != Some(Component::RootDir) {
        return Err(Code::PlanChanged);
    }
    let mut dir = File::open("/").map_err(|_| Code::PlanChanged)?;
    for component in components {
        let Component::Normal(name) = component else {
            return Err(Code::PlanChanged);
        };
        dir = openat(&dir, name, open_flags() | OFlag::O_DIRECTORY, Mode::empty())
            .map(File::from)
            .map_err(|_| Code::PlanChanged)?;
    }
    let meta = dir.metadata().map_err(|_| Code::PlanChanged)?;
    if (meta.dev(), meta.ino()) != id {
        return Err(Code::PlanChanged);
    }
    Ok(dir)
}

fn skip(error: Errno) -> SkipReason {
    match error {
        Errno::ELOOP | Errno::ENOTDIR => SkipReason::NotAFile,
        _ => SkipReason::Unreadable,
    }
}

// Validate before splitting so openat sees only one child name at a time.
fn open_file(root: &File, path: &str) -> Result<File, SkipReason> {
    if !valid_relative_path(path) {
        return Err(SkipReason::NotAFile);
    }
    let mut dir = root.try_clone().map_err(|_| SkipReason::Unreadable)?;
    let mut parts = path.split('/').peekable();
    while let Some(name) = parts.next() {
        if parts.peek().is_some() {
            dir = File::from(openat(&dir, name, open_flags() | OFlag::O_DIRECTORY, Mode::empty()).map_err(skip)?);
            continue;
        }
        // Avoid opening devices in the first place. A racing substitution must
        // still pass the nonblocking, no-follow open and the descriptor checks.
        let before = fstatat(&dir, name, AtFlags::AT_SYMLINK_NOFOLLOW).map_err(skip)?;
        if before.st_nlink != 1 || SFlag::from_bits_truncate(before.st_mode) & SFlag::S_IFMT != SFlag::S_IFREG {
            return Err(SkipReason::NotAFile);
        }
        let file = File::from(openat(&dir, name, open_flags(), Mode::empty()).map_err(skip)?);
        let meta = file.metadata().map_err(|_| SkipReason::Unreadable)?;
        if !meta.is_file() || meta.nlink() != 1 || meta.dev() != before.st_dev as u64 || meta.ino() != before.st_ino {
            return Err(SkipReason::NotAFile);
        }
        return Ok(file);
    }
    Err(SkipReason::NotAFile)
}

type Rows = BTreeSet<(usize, usize)>;

fn read_file(file: &mut File, matcher: &Matcher, budget: &mut u64, cancelled: &AtomicBool) -> Result<Rows, Code> {
    let before = *budget;
    let rows = compare(file, matcher, budget, cancelled)?;
    // At the exact limit use the open regular file's current size to check EOF.
    // A one-byte probe would read beyond the approved budget.
    if *budget == 0 && file.metadata().map_err(|_| Code::Incomplete)?.len() > before {
        return Err(Code::ResultTooLarge);
    }
    Ok(rows)
}

fn compare(source: &mut impl Read, matcher: &Matcher, budget: &mut u64, cancelled: &AtomicBool) -> Result<Rows, Code> {
    let mut bytes = Zeroizing::new(vec![0; CHUNK]);
    let mut rows = BTreeSet::new();
    let mut seen = vec![0; matcher.outputs.len()];
    let mut state = 0;
    let mut line = 1;
    while *budget > 0 {
        check(cancelled)?;
        let room = (*budget).min(CHUNK as u64) as usize;
        let count = match source.read(&mut bytes[..room]) {
            Ok(0) => break,
            Ok(n) => n,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return Err(Code::Incomplete),
        };
        *budget -= count as u64;
        check(cancelled)?;
        for &byte in &bytes[..count] {
            line += usize::from(byte == b'\n');
            state = matcher.advance(state, byte);
            // Keep comparing after the extra row proves truncation. Never
            // accumulate the unbounded list of occurrences in repetitive data.
            let mut output = matcher.nodes[state as usize].output;
            while output != 0 && rows.len() <= MAX_HITS {
                // Each output has a fixed suffix chain. Repeated matches on
                // this line already contributed every one of those rows.
                let index = output as usize - 1;
                if seen[index] == line {
                    break;
                }
                seen[index] = line;
                let found = &matcher.outputs[index];
                rows.insert((line - found.newlines, found.alias));
                output = found.next;
            }
        }
    }
    Ok(rows)
}

// A sparse Aho-Corasick trie carries partial matches across reads. Unlike the
// output masker we need every matching alias, including suffixes and ties.
#[derive(Default)]
struct Node {
    child: u32,
    sibling: u32,
    fail: u32,
    output: u32,
}

struct Output {
    alias: usize,
    newlines: usize,
    next: u32,
}

struct Matcher {
    nodes: Vec<Node>,
    bytes: Zeroizing<Vec<u8>>,
    first: Zeroizing<Vec<u32>>,
    outputs: Vec<Output>,
}

impl Matcher {
    fn new(values: &[(String, Zeroizing<String>)], cancelled: &AtomicBool) -> Result<Self, Code> {
        let mut remaining = MAX_VALUE_BYTES;
        let mut patterns = Vec::new();
        for (alias, (_, value)) in values.iter().enumerate() {
            check(cancelled)?;
            remaining = remaining.checked_sub(value.len()).ok_or(Code::ResultTooLarge)?;
            if value.len() >= MIN_BYTES {
                patterns.extend(forms(value).into_iter().map(|form| (alias, form)));
            }
        }
        // Allocate once before storing any secret byte. The input limit and
        // finite form expansion keep every state and output index within u32.
        let capacity = 1 + patterns.iter().map(|(_, form)| form.len()).sum::<usize>();
        let mut matcher = Self {
            nodes: Vec::with_capacity(capacity),
            bytes: Zeroizing::new(Vec::with_capacity(capacity)),
            first: Zeroizing::new(vec![0; 256]),
            outputs: Vec::new(),
        };
        matcher.nodes.push(Node::default());
        matcher.bytes.push(0);
        for (alias, form) in patterns {
            check(cancelled)?;
            matcher.insert(alias, &form);
        }
        matcher.link(cancelled)?;
        Ok(matcher)
    }

    // A filename or template alias can itself contain the value being reported.
    // Sanitize before retaining the label for the desktop and explicit copy.
    fn label(&self, text: &str) -> String {
        let mut state = 0;
        for byte in text.bytes() {
            state = self.advance(state, byte);
            if self.nodes[state as usize].output != 0 {
                return "[redacted]".into();
            }
        }
        text.to_owned()
    }

    fn child(&self, state: u32, byte: u8) -> u32 {
        if state == 0 {
            return self.first[usize::from(byte)];
        }
        let mut child = self.nodes[state as usize].child;
        while child != 0 && self.bytes[child as usize] != byte {
            child = self.nodes[child as usize].sibling;
        }
        child
    }

    fn advance(&self, mut state: u32, byte: u8) -> u32 {
        loop {
            let next = self.child(state, byte);
            if next != 0 || state == 0 {
                return next;
            }
            state = self.nodes[state as usize].fail;
        }
    }

    fn insert(&mut self, alias: usize, form: &[u8]) {
        let mut state = 0;
        for &byte in form {
            let mut next = self.child(state, byte);
            if next == 0 {
                next = self.nodes.len() as u32;
                self.nodes.push(Node {
                    sibling: self.nodes[state as usize].child,
                    ..Node::default()
                });
                self.bytes.push(byte);
                self.nodes[state as usize].child = next;
                if state == 0 {
                    self.first[usize::from(byte)] = next;
                }
            }
            state = next;
        }
        let node = &mut self.nodes[state as usize];
        self.outputs.push(Output {
            alias,
            newlines: form.iter().filter(|&&b| b == b'\n').count(),
            next: node.output,
        });
        node.output = self.outputs.len() as u32;
    }

    // Visit shallower states first so suffix outputs are complete before
    // attaching them to a longer pattern's list.
    fn link(&mut self, cancelled: &AtomicBool) -> Result<(), Code> {
        let mut queue = VecDeque::from([0]);
        while let Some(state) = queue.pop_front() {
            check(cancelled)?;
            let parent = state as usize;
            let mut child = self.nodes[parent].child;
            while child != 0 {
                let i = child as usize;
                if parent != 0 {
                    let fail = self.advance(self.nodes[parent].fail, self.bytes[i]);
                    self.nodes[i].fail = fail;
                    let suffix = self.nodes[fail as usize].output;
                    let mut tail = self.nodes[i].output;
                    if tail == 0 {
                        self.nodes[i].output = suffix;
                    } else {
                        while self.outputs[tail as usize - 1].next != 0 {
                            tail = self.outputs[tail as usize - 1].next;
                        }
                        self.outputs[tail as usize - 1].next = suffix;
                    }
                }
                queue.push_back(child);
                child = self.nodes[i].sibling;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
