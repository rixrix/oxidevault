//! `agent show`: texts for a coding agent, held in this binary and printed on request.
//!
//! The CLI writes nothing into a coding tool's configuration. Where a text goes is the
//! person's choice, and the copy in the binary is as trustworthy as the CLI itself.
//!
//! @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-7] [NFR-7] [DES-FILES] [DES-SEC]

use std::io::Write;

use super::Failure;

/// Stands for the build in the skill's text.
const BUILD: &str = "@BUILD@";

/// A text that `agent show` prints.
#[derive(Clone, Copy)]
pub(crate) enum Text {
    /// The skill `run-with-oxidevault`.
    Skill,
    /// A few lines for a project's or a person's own instructions file.
    Instructions,
    /// Optional user-level command checks for Claude Code and Codex.
    Hooks,
}

impl Text {
    /// The names on the command line.
    pub(crate) const NAMES: [&str; 3] = ["skill", "instructions", "hooks"];

    pub(crate) fn named(name: &str) -> Option<Self> {
        match name {
            "skill" => Some(Self::Skill),
            "instructions" => Some(Self::Instructions),
            "hooks" => Some(Self::Hooks),
            _ => None,
        }
    }

    fn render(self) -> String {
        match self {
            // The build lets `diagnose --skill-build` tell an old copy from this one.
            Self::Skill => {
                include_str!("../assets/agents/skill.md").replace(BUILD, &oxidevault_access::build_id::current())
            }
            Self::Instructions => include_str!("../assets/agents/instructions.md").to_owned(),
            Self::Hooks => include_str!("../assets/agents/hooks.md").to_owned(),
        }
    }
}

/// Print one text as it is, for a file or a pipe as much as for a terminal.
pub(crate) fn show(text: Text, out: &mut impl Write) -> Result<(), Failure> {
    out.write_all(text.render().as_bytes())
        .map_err(|_| Failure::transport())
}
