#!/usr/bin/env rust-script
//! Apply one title policy to local messages, PR titles and the actual commits in a PR.
//! @see docs/specs/500-desktop-distribution/spec.md [NFR-1]
//! @see docs/specs/500-desktop-distribution/design.md [DES-OVR]
#![forbid(unsafe_code)]
#![allow(clippy::print_stdout, reason = "Report the release signal to the contributor")]

use std::env;
use std::error::Error;
use std::fs;
use std::process::Command;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

// @see docs/specs/500-desktop-distribution/spec.md [NFR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-OVR]
fn validate(message: &str) -> Result<&'static str> {
    let title = message.trim_end_matches(['\r', '\n']);
    if title.chars().any(char::is_control) {
        return Err("use one title only, without a body or trailers".into());
    }
    if title.chars().count() > 72 {
        return Err("limit the title to 72 characters".into());
    }
    let (prefix, subject) = title.split_once(": ").ok_or("expected type(scope): description")?;
    if subject.is_empty()
        || subject.trim() != subject
        || subject.ends_with('.')
        || !subject.chars().any(char::is_alphanumeric)
    {
        return Err("write a description without extra spaces or a final period".into());
    }
    let breaking = prefix.ends_with('!');
    let prefix = prefix.strip_suffix('!').unwrap_or(prefix);
    let kind = if let Some((kind, scope)) = prefix.split_once('(') {
        let scope = scope.strip_suffix(')').ok_or("close the scope before the optional !")?;
        if !scope
            .split('-')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
        {
            return Err("use a lowercase scope with optional digits and hyphens".into());
        }
        kind
    } else {
        prefix
    };
    let impact = match kind {
        "feat" => "minor",
        "fix" | "perf" => "patch",
        "build" | "chore" | "ci" | "docs" | "refactor" | "revert" | "style" | "test" => "maintenance",
        _ => return Err("unknown type, see docs/agents/git.md".into()),
    };
    Ok(if breaking { "major" } else { impact })
}

// @see docs/specs/500-desktop-distribution/spec.md [NFR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-OVR]
fn check_pr() -> Result<()> {
    let impact = validate(&env::var("PR_TITLE")?)?;
    println!("PR title release signal: {impact}");
    // Compare the submitted head to its base, excluding GitHub's synthetic merge.
    let range = format!("{}..{}", env::var("BASE_SHA")?, env::var("HEAD_SHA")?);
    let log = Command::new("git")
        .args(["log", "-z", "--format=%H %B", &range, "--"])
        .output()?;
    if !log.status.success() || log.stdout.is_empty() {
        return Err("cannot read PR commits, check the base, head and checkout depth".into());
    }
    validate_commits(impact, std::str::from_utf8(&log.stdout)?)
}

fn validate_commits(impact: &str, records: &str) -> Result<()> {
    for record in records.split_terminator('\0') {
        let (sha, message) = record.split_once(' ').ok_or("invalid Git log record")?;
        let signal = validate(message).map_err(|error| format!("commit {sha}: {error}"))?;
        if signal == "major" && impact != "major" {
            return Err(format!("commit {sha} marks a breaking change, include ! in the PR title").into());
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let arg = env::args_os().nth(1).ok_or("usage: title.rs <message-file> | --pr")?;
    if arg == "--pr" {
        return check_pr();
    }
    let mut message = fs::read_to_string(arg)?;
    // Git removes its editor guidance on save. A literal comment in git commit -m is a body.
    if env::var_os("GIT_EDITOR").is_none_or(|editor| editor != ":") {
        message = message
            .lines()
            .filter(|line| !line.starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n");
    }
    validate(&message)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{validate, validate_commits};

    #[test]
    fn checks_every_commit_and_preserves_breaking_changes() {
        let breaking = "abc docs: explain migration\n\0def feat!: change format\n\0";
        assert!(validate_commits("major", breaking).is_ok());
        assert!(validate_commits("minor", breaking).is_err());
        let body = "abc fix: handle errors\n\0def docs: explain recovery\n\nbody\n\0";
        assert!(validate_commits("patch", body).is_err());
    }

    #[test]
    fn classifies_conventional_titles() {
        for (title, expected) in [
            ("feat: add groups\n", "minor"),
            ("fix(kdbx-4): reject invalid data\r\n", "patch"),
            ("perf: reduce allocations", "patch"),
            ("docs: explain backups", "maintenance"),
            ("refactor(core)!: change the API", "major"),
            ("feat!: replace the export format", "major"),
        ] {
            assert_eq!(validate(title).unwrap(), expected);
        }
    }

    #[test]
    fn rejects_invalid_messages() {
        for title in [
            "",
            "update",
            "Fix: typo",
            "other: change",
            "fix(): change",
            "feat(UI): change",
            "fix(a--b): change",
            "fix!!: change",
            "fix: ",
            "fix:  change",
            "fix: change.",
            "fix: change ",
            "fix: change\n\nbody",
            "fix: change\nSigned-off-by: author",
            "fix: change\n# body",
        ] {
            assert!(validate(title).is_err(), "{title:?}");
        }
    }

    #[test]
    fn counts_characters_including_prefix_and_scope() {
        let title = format!("fix: {}", "é".repeat(67));
        assert!(validate(&title).is_ok());
        assert!(validate(&format!("{title}x")).is_err());
    }
}
