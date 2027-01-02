//! Offline checks and approved exact comparisons. No excerpts or arbitrary error messages enter a report.
// @see docs/specs/410-agent-tools/spec.md [FR-4] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-FILES]

#[cfg(target_os = "macos")]
mod exact;
mod index;

#[cfg(target_os = "macos")]
pub(super) use exact::run as exact;

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, Read as _, Write};
use std::path::{Path, PathBuf};

use oxidevault_access::{matchers, template};
use serde_json::json;
use zeroize::Zeroizing;

const LIMIT: usize = 1024 * 1024;
const HOME_FILES: &[&str] = &[
    ".claude/CLAUDE.md",
    ".claude/settings.json",
    ".claude/settings.local.json",
    ".codex/config.toml",
    ".codex/hooks.json",
    ".codex/AGENTS.md",
    ".mcp.json",
];

#[derive(Default)]
struct Report {
    findings: BTreeSet<(&'static str, String, usize, &'static str)>,
    skips: BTreeSet<(&'static str, String, &'static str)>,
    context: BTreeSet<(String, &'static str)>,
    partial: bool,
    redactions: usize,
}

fn safe(path: &Path) -> String {
    path.iter()
        .map(|segment| {
            let Some(text) = segment.to_str() else {
                return "[redacted]".to_owned();
            };
            if text.len() > 120
                || text.contains(['=', '@', ':'])
                || matchers::find(&[text]).is_some()
                || text
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|s| s.len() >= 24 && s.contains(|c: char| c.is_ascii_digit()))
            {
                return "[redacted]".to_owned();
            }
            text.chars().flat_map(char::escape_default).collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

impl Report {
    // Enumeration is sorted. Number masked names before deduplicating lines
    // so two files cannot collapse into a single finding or skip.
    fn display(&mut self, path: &Path) -> String {
        let name = safe(path);
        if name.contains("[redacted]") {
            self.redactions += 1;
            format!("{name} #{}", self.redactions)
        } else {
            name
        }
    }

    fn skip(&mut self, source: &'static str, path: &Path, reason: &'static str) {
        let name = self.display(path);
        self.skips.insert((source, name, reason));
    }

    fn incomplete(&mut self, source: &'static str, path: &Path, reason: &'static str) {
        self.partial = true;
        self.skip(source, path, reason);
    }

    fn check(&mut self, source: &'static str, path: &Path, bytes: &[u8]) {
        if bytes.len() > LIMIT {
            return self.skip(source, path, "oversize");
        }
        let Ok(text) = str::from_utf8(bytes) else {
            return self.skip(source, path, "binary");
        };
        if text.contains('\0') {
            return self.skip(source, path, "binary");
        }
        let name = self.display(path);
        for (i, line) in text.lines().enumerate() {
            for kind in matchers::line_kinds(line) {
                self.findings
                    .insert((source, name.clone(), i + 1, crate::render::kind_name(kind)));
            }
        }
    }

    fn render(&self, json_output: bool, out: &mut impl Write) -> io::Result<u8> {
        let (status, code) = if self.partial {
            ("incomplete", 5)
        } else if self.findings.is_empty() {
            ("clean", 0)
        } else {
            ("finding", 6)
        };
        if json_output {
            let findings = self
                .findings
                .iter()
                .map(|(source, path, line, kind)| json!({"source":source,"path":path,"line":line,"kind":kind}))
                .collect::<Vec<_>>();
            let skipped = self
                .skips
                .iter()
                .map(|(source, path, reason)| json!({"source":source,"path":path,"reason":reason}))
                .collect::<Vec<_>>();
            let context = self
                .context
                .iter()
                .map(|(path, state)| json!({"path":path,"state":state}))
                .collect::<Vec<_>>();
            writeln!(
                out,
                "{}",
                json!({"status":status,"findings":findings,"skipped":skipped,"container":context})
            )?;
        } else {
            for (source, path, line, kind) in &self.findings {
                writeln!(out, "{source} {path}:{line} {kind}")?;
            }
            for (source, path, reason) in &self.skips {
                writeln!(out, "Skipped {source} {path} ({reason})")?;
            }
            for (path, state) in &self.context {
                writeln!(out, "Container context {path} {state}")?;
            }
            writeln!(
                out,
                "Scan {status}. {} {}, {} skipped.",
                self.findings.len(),
                if self.findings.len() == 1 {
                    "finding"
                } else {
                    "findings"
                },
                self.skips.len()
            )?;
        }
        Ok(code)
    }
}

fn read(path: &Path) -> io::Result<Zeroizing<Vec<u8>>> {
    let file = template::open_file(path)?;
    let mut data = Zeroizing::new(Vec::with_capacity(
        (file.metadata()?.len().min(LIMIT as u64) + 1) as usize,
    ));
    file.take((LIMIT + 1) as u64).read_to_end(&mut data)?;
    Ok(data)
}

fn agent(path: &Path) -> bool {
    path.starts_with(".claude")
        || path.starts_with(".codex")
        || matches!(
            path.file_name().and_then(|s| s.to_str()),
            Some("AGENTS.md" | "CLAUDE.md" | ".mcp.json")
        )
}

// @see docs/specs/410-agent-tools/spec.md [FR-4] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-FILES]
fn walk(root: &Path, report: &mut Report) {
    let mut dirs = vec![PathBuf::new()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = fs::read_dir(root.join(&dir)) else {
            report.incomplete("project", &dir, "unreadable");
            continue;
        };
        let mut entries: Vec<_> = entries.collect();
        entries.sort_by_key(|entry| entry.as_ref().ok().map(fs::DirEntry::file_name));
        for item in entries {
            let Ok(entry) = item else {
                report.incomplete("project", &dir, "unreadable");
                continue;
            };
            if entry.file_name().eq_ignore_ascii_case(".git") {
                continue;
            }
            let path = dir.join(entry.file_name());
            let source = if agent(&path) { "agent" } else { "project" };
            match fs::symlink_metadata(entry.path()) {
                Ok(m) if linked(&m) => report.skip(source, &path, "link"),
                Ok(m) if m.is_dir() => dirs.push(path),
                Ok(m) if m.is_file() => file(root, source, &path, report),
                Ok(_) => report.skip(source, &path, "non-file"),
                Err(_) => report.incomplete(source, &path, "unreadable"),
            }
        }
    }
}

fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    m.is_symlink()
}

fn file(root: &Path, source: &'static str, path: &Path, report: &mut Report) {
    match read(&root.join(path)) {
        Ok(bytes) => report.check(source, path, &bytes),
        Err(_) => report.incomplete(source, path, "unreadable"),
    }
}

fn home(report: &mut Report) {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let Some(root) = env::var_os(key).map(PathBuf::from).filter(|dir| dir.is_absolute()) else {
        return report.incomplete("home", Path::new("."), "unavailable");
    };
    'files: for name in HOME_FILES {
        let path = Path::new(name);
        let mut current = root.clone();
        for part in std::iter::once(std::ffi::OsStr::new("")).chain(path.iter()) {
            current.push(part);
            match fs::symlink_metadata(&current) {
                Ok(m) if linked(&m) => {
                    report.skip("home", path, "link");
                    continue 'files;
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound && current != root => continue 'files,
                Err(_) => {
                    report.incomplete("home", path, "unreadable");
                    continue 'files;
                }
            }
        }
        file(&root, "home", path, report);
    }
}

// @see docs/specs/410-agent-tools/spec.md [FR-4] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-FILES]
// Only assert an exclusion for the simple root rules we can establish.
// Negation, globs and alternate ignore files need a review in the build tool.
fn container(root: &Path, report: &mut Report) {
    let docker = match fs::symlink_metadata(root.join("Dockerfile")) {
        Ok(m) => m.is_file() && !linked(&m),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(_) => false,
    };
    let standard = matches!(fs::symlink_metadata(root.join("Dockerfile.dockerignore")),Err(e) if e.kind()==io::ErrorKind::NotFound);
    let ignore = root.join(".dockerignore");
    let rules = match read(&ignore) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some(Zeroizing::new(Vec::new())),
        Err(_) => None,
    };
    let lines = rules
        .as_ref()
        .filter(|data| data.len() <= LIMIT)
        .and_then(|data| str::from_utf8(data).ok())
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.starts_with('#'))
                .collect::<Vec<_>>()
        });
    let known = lines.filter(|lines| {
        docker
            && standard
            && lines
                .iter()
                .all(|line| !line.contains(['!', '*', '?', '[', ']', '\\', '\0']))
    });
    let Ok(entries) = fs::read_dir(root) else {
        return report.incomplete("container", Path::new("."), "unreadable");
    };
    let mut entries: Vec<_> = entries.collect();
    entries.sort_by_key(|entry| entry.as_ref().ok().map(fs::DirEntry::file_name));
    for entry in entries {
        let Ok(entry) = entry else {
            report.incomplete("container", Path::new("."), "unreadable");
            continue;
        };
        let name = entry.file_name();
        let path = Path::new(&name);
        let Some(name) = name.to_str() else { continue };
        if !matches!(
            name,
            ".env" | ".claude" | ".codex" | ".mcp.json" | "AGENTS.md" | "CLAUDE.md"
        ) && !name.starts_with(".env.")
        {
            continue;
        }
        let state = match &known {
            None => "unknown",
            Some(lines) if lines.iter().any(|line| line.trim_matches('/') == name) => "excluded",
            Some(_) => "included",
        };
        let display = report.display(path);
        report.context.insert((display, state));
    }
}

// @see docs/specs/410-agent-tools/spec.md [FR-4] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-FILES]
pub(super) fn run(include_home: bool, json: bool, out: &mut impl Write) -> io::Result<u8> {
    let mut report = Report::default();
    if let Ok(root) = env::current_dir() {
        walk(&root, &mut report);
        index::visit(&root, &mut report);
        container(&root, &mut report);
    } else {
        report.incomplete("project", Path::new("."), "unavailable");
    }
    if include_home {
        home(&mut report);
    }
    report.render(json, out)
}
