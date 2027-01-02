#!/usr/bin/env rust-script
//! Check feature folder structure, requirement IDs and references from tracked source files.
//! @see docs/specs/500-desktop-distribution/spec.md [NFR-2]
//! @see docs/specs/500-desktop-distribution/design.md [DES-TRACE]
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

type Catalog = BTreeMap<String, BTreeSet<String>>;
type Result<T> = std::result::Result<T, Box<dyn Error>>;

// Match the documented AFX requirement table and design headings, never a mention in prose.
fn definitions(text: &str, design: bool) -> Result<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    for line in text.lines() {
        let key = if design {
            line.strip_prefix("## [")
                .and_then(|s| s.split_once(']'))
                .map(|(id, _)| id)
        } else {
            line.strip_prefix('|')
                .and_then(|s| s.split_once('|'))
                .map(|(id, _)| id.trim())
        };
        if design && line.starts_with("## ") {
            let valid = key.and_then(|id| id.strip_prefix("DES-")).is_some_and(|suffix| {
                suffix
                    .split('-')
                    .all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
            });
            if !valid {
                return Err(format!("missing or invalid design ID in {line}").into());
            }
        }
        let Some(id) = key else { continue };
        let matches = if design {
            id.starts_with("DES-")
        } else {
            id.starts_with("FR-") || id.starts_with("NFR-")
        };
        if matches && !ids.insert(id.to_owned()) {
            return Err(format!("duplicate definition {id}").into());
        }
    }
    if ids.is_empty() {
        return Err("no definitions".into());
    }
    Ok(ids)
}

fn check_ids(ids: &BTreeSet<String>, text: &str) -> Result<()> {
    let mut count = 0;
    for word in text.split_whitespace() {
        let id = word
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .ok_or("expected [ID]")?;
        if !ids.contains(id) {
            return Err(format!("undefined ID {id}").into());
        }
        count += 1;
    }
    if count == 0 {
        return Err("missing ID".into());
    }
    Ok(())
}

// @see docs/specs/500-desktop-distribution/spec.md [NFR-2]
// @see docs/specs/500-desktop-distribution/design.md [DES-TRACE] [DES-TEST]
fn ordered_headings(text: &str, expected: &[&str]) -> Result<()> {
    let mut headings = text.lines().filter(|line| line.starts_with("##"));
    for &heading in expected {
        if !headings.any(|line| line.trim_end() == heading) {
            return Err(format!("missing or out of order: {heading}").into());
        }
    }
    Ok(())
}

// The public templates carry no task state or execution history. Check their simple
// frontmatter separately from Markdown examples in the body.
fn check_companion(text: &str, kind: &str) -> Result<()> {
    let mut lines = text.lines();
    if lines.next() != Some("---") {
        return Err("missing frontmatter".into());
    }
    let mut fields = BTreeMap::new();
    for line in lines {
        if line == "---" {
            if fields.get("afx") != Some(&"true") || fields.get("type") != Some(&kind) {
                return Err(format!("expected AFX type {kind}").into());
            }
            if fields.contains_key("status") {
                return Err(format!("{kind} cannot have lifecycle status").into());
            }
            return Ok(());
        }
        if let Some((key, value)) = line.split_once(':') {
            fields.insert(key.trim(), value.trim());
        }
    }
    Err("unterminated frontmatter".into())
}

// @see docs/specs/500-desktop-distribution/spec.md [NFR-2]
// @see docs/specs/500-desktop-distribution/design.md [DES-TRACE]
fn check_layout(base: &str, spec: &str, design: &str) -> Result<()> {
    ordered_headings(
        spec,
        &[
            "## References",
            "## Problem Statement",
            "## User Stories",
            "### Primary Users",
            "### Stories",
            "## Requirements",
            "### Functional Requirements",
            "### Non-Functional Requirements",
            "## Acceptance Criteria",
            "## Non-Goals (Out of Scope)",
            "## Open Questions",
            "## Dependencies",
        ],
    )
    .map_err(|e| format!("{base}/spec.md: {e}"))?;
    ordered_headings(
        design,
        &[
            "## [DES-OVR] Overview",
            "## [DES-ARCH] Architecture",
            "## [DES-UI] User Interface & UX",
            "## [DES-DEC] Key Decisions",
            "## [DES-DATA] Data Model",
            "## [DES-API] API Contracts",
            "## [DES-FILES] File Structure",
            "## [DES-DEPS] Dependencies",
            "## [DES-SEC] Security Considerations",
            "## [DES-ERR] Error Handling",
            "## [DES-TEST] Testing Strategy",
            "## [DES-ROLLOUT] Migration / Rollout Plan",
        ],
    )
    .map_err(|e| format!("{base}/design.md: {e}"))?;
    for (file, kind) in [("tasks.md", "TASKS"), ("journal.md", "JOURNAL")] {
        let path = format!("{base}/{file}");
        let text = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
        check_companion(&text, kind).map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(())
}

fn catalog() -> Result<Catalog> {
    let mut docs = Catalog::new();
    for entry in fs::read_dir("docs/specs")? {
        let entry = entry?;
        let slug = entry.file_name().into_string().map_err(|_| "invalid folder name")?;
        if !entry.file_type()?.is_dir() || slug == "900-sprint" || slug == "00-blueprint" {
            continue;
        }
        let base = format!("docs/specs/{slug}");
        let spec = format!("{base}/spec.md");
        let design = format!("{base}/design.md");
        let requirements = fs::read_to_string(&spec).map_err(|e| format!("{spec}: {e}"))?;
        let text = fs::read_to_string(&design).map_err(|e| format!("{design}: {e}"))?;
        check_layout(&base, &requirements, &text)?;
        let req = definitions(&requirements, false).map_err(|e| format!("{spec}: {e}"))?;
        let sections = definitions(&text, true).map_err(|e| format!("{design}: {e}"))?;
        let mut linked = BTreeSet::new();
        for (n, line) in text.lines().enumerate() {
            if let Some(refs) = line
                .strip_prefix("<!-- @see spec.md ")
                .and_then(|s| s.strip_suffix(" -->"))
            {
                check_ids(&req, refs).map_err(|e| format!("{design}:{}: {e}", n + 1))?;
                linked.extend(refs.split_whitespace().map(|s| s.trim_matches(['[', ']']).to_owned()));
            }
        }
        if let Some(id) = req.difference(&linked).next() {
            return Err(format!("{design}: no design reference to {id}").into());
        }
        docs.insert(spec, req);
        docs.insert(design, sections);
    }
    if docs.is_empty() {
        return Err("no feature folders".into());
    }
    Ok(docs)
}

fn source(path: &str) -> bool {
    path == "Cargo.toml"
        || path.starts_with(".githooks/")
        || matches!(
            Path::new(path).extension().and_then(|s| s.to_str()),
            Some(
                "rs" | "ts"
                    | "js"
                    | "mjs"
                    | "cjs"
                    | "sh"
                    | "py"
                    | "awk"
                    | "css"
                    | "html"
                    | "rc"
                    | "iss"
                    | "desktop"
                    | "yml"
            )
        )
}

// @see docs/specs/500-desktop-distribution/spec.md [NFR-2]
// @see docs/specs/500-desktop-distribution/design.md [DES-TRACE]
fn references(docs: &Catalog, text: &str) -> Result<()> {
    let mut specs = BTreeSet::new();
    let mut designs = BTreeSet::new();
    for (n, line) in text.lines().enumerate() {
        let Some((prefix, target)) = line.split_once("@see ") else {
            continue;
        };
        if !matches!(prefix.trim(), "//" | "///" | "//!" | "#" | ";" | "<!--" | "/*") {
            continue;
        }
        let target = target.trim_end_matches(" -->").trim_end_matches(" */");
        let (path, ids) = target
            .split_once(' ')
            .ok_or_else(|| format!("line {}: missing IDs", n + 1))?;
        let known = docs
            .get(path)
            .ok_or_else(|| format!("line {}: unknown spec path {path}", n + 1))?;
        check_ids(known, ids).map_err(|e| format!("line {}: {path}: {e}", n + 1))?;
        if n < 40 {
            if let Some(folder) = path.strip_suffix("/spec.md") {
                specs.insert(folder);
            } else if let Some(folder) = path.strip_suffix("/design.md") {
                designs.insert(folder);
            }
        }
    }
    if specs.is_disjoint(&designs) {
        return Err("missing a matching feature spec and design in first 40 lines".into());
    }
    Ok(())
}

fn main() -> Result<()> {
    let docs = catalog()?;
    let tracked = Command::new("git").args(["ls-files", "-z"]).output()?;
    if !tracked.status.success() {
        return Err("git ls-files failed".into());
    }
    for path in std::str::from_utf8(&tracked.stdout)?
        .split_terminator('\0')
        .filter(|s| source(s))
    {
        let text = fs::read_to_string(path)?;
        references(&docs, &text).map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // @see docs/specs/500-desktop-distribution/spec.md [NFR-2]
    // @see docs/specs/500-desktop-distribution/design.md [DES-TRACE] [DES-TEST]
    #[test]
    fn rejects_incomplete_feature_templates() -> Result<()> {
        let headings = ["## Requirements", "### Functional Requirements"];
        ordered_headings("## Requirements\n### Notes\n### Functional Requirements", &headings)?;
        assert!(ordered_headings("## Requirements", &headings).is_err());
        assert!(ordered_headings("### Functional Requirements\n## Requirements", &headings).is_err());
        assert!(definitions("## [DES-OVR] Overview\n## No ID", true).is_err());
        for id in ["DES-", "DES-X-", "DES--X", "DES-lower", "DES-A B"] {
            assert!(definitions(&format!("## [DES-OVR] Overview\n## [{id}] Extra"), true).is_err());
        }
        let tasks = "---\nafx: true\ntype: TASKS\n---\n# Tasks";
        check_companion(tasks, "TASKS")?;
        assert!(check_companion(tasks, "JOURNAL").is_err());
        assert!(check_companion(&tasks.replace("type:", "status: Draft\ntype:"), "TASKS").is_err());
        assert!(check_companion("---\nafx: true\ntype: JOURNAL", "JOURNAL").is_err());
        Ok(())
    }

    #[test]
    // @see docs/specs/500-desktop-distribution/spec.md [NFR-2]
    // @see docs/specs/500-desktop-distribution/design.md [DES-TRACE]
    fn rejects_unknown_documents_and_misplaced_ids() -> Result<()> {
        let docs = Catalog::from([
            ("a/spec.md".into(), definitions("| FR-1 | Read |", false)?),
            ("a/design.md".into(), definitions("## [DES-READ] Read", true)?),
            ("b/design.md".into(), definitions("## [DES-READ] Read", true)?),
        ]);
        let valid = "// @see a/spec.md [FR-1]\n// @see a/design.md [DES-READ]";
        references(&docs, valid)?;
        for broken in [
            valid.replace("a/spec", "b/spec"),
            valid.replace("a/design", "b/design"),
            valid.replace("[FR-1]", "[DES-READ]"),
            valid.replace("[FR-1]", "[FR-1] [FR-2]"),
            valid.replace("[DES-READ]", ""),
        ] {
            assert!(references(&docs, &broken).is_err());
        }
        assert!(definitions("| FR-1 | A |\n| FR-1 | B |", false).is_err());
        assert!(references(&docs, "// @see a/spec.md [FR-1]").is_err());
        Ok(())
    }
}
