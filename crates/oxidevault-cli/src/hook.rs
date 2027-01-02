//! Host calls are deliberately separate from human-readable command reports.
// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]
use std::ffi::OsString;
use std::io::{self, Write as _};
use std::process::ExitCode;

use oxidevault_access::hooks;

use super::command_check::{self, Outcome};

pub(super) const HOSTS: [&str; 2] = ["claude-code", "codex"];

const REFUSAL: &str = "OxideVault refused this command. Use oxidevault-cli run with bound values. The original input may be in session history. Rotate any exposed credential.";

// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]
/// Recognise hook invocations before normal help or usage handling. Conflicting
/// flags, unknown hosts and non-UTF-8 values get the same fixed refusal.
pub(super) fn dispatch(args: &[OsString]) -> Option<ExitCode> {
    let (verb, options) = args.split_first()?;
    if verb != "scan"
        || !options
            .iter()
            .any(|arg| arg == "--hook" || arg.as_encoded_bytes().starts_with(b"--hook="))
    {
        return None;
    }
    let host = match options {
        [flag, value] if flag == "--hook" => value.to_str(),
        [option] => option.to_str().and_then(|s| s.strip_prefix("--hook=")),
        _ => None,
    };
    // Both hosts currently send the same three required fields. Neither
    // metadata nor a path from the event can select a program or a client.
    let clean = match host {
        Some(name) if HOSTS.contains(&name) => command_check::read_bounded(hooks::EVENT_LIMIT)
            .and_then(|event| hooks::command(&event))
            .is_some_and(|command| command_check::check(command.as_bytes()) == Outcome::Clean),
        _ => false,
    };
    if clean {
        return Some(ExitCode::SUCCESS);
    }
    // The hook contract uses 2 for a refusal. The offline scanner's status 6
    // is not a blocking response with the default failure policy.
    let _ = writeln!(io::stderr().lock(), "{REFUSAL}");
    Some(ExitCode::from(2))
}
