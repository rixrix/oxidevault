//! Help text and the next step for each state a person can reach.
//!
//! Guidance is written to stderr. Results that a tool parses stay on stdout. No text
//! here is built from a field value or a literal template value: only alias names, the
//! template file name, the environment name and the local access socket path appear.

#[cfg(target_os = "macos")]
use std::io::{self, Write as _};
use std::path::PathBuf;

use oxidevault_access::protocol::Code;

/// Printed once before a request that waits for a decision in the desktop. The same plain
/// line is used with and without a terminal, so a captured log shows why a command paused.
#[cfg(target_os = "macos")]
pub(crate) const WAITING: &str = "Waiting for approval in OxideVault (60 s)…";

/// Socket file name inside the `ipc` folder of the local access directory. The transport
/// keeps its own copy private; this one is only ever printed.
const SOCKET: &str = "broker.sock";

#[derive(Clone, Copy)]
pub(crate) enum Topic {
    Top,
    Check,
    Status,
    Setup,
    Pair,
    Run,
    Agent,
    WorkflowStatus,
}

impl Topic {
    /// The words that follow `oxidevault-cli` to reach this topic's help.
    pub(crate) fn command(self) -> &'static str {
        match self {
            Self::Top => "",
            Self::Check => "check ",
            Self::Status => "status ",
            Self::Setup => "setup ",
            Self::Pair => "pair ",
            Self::Run => "run ",
            Self::Agent => "agent ",
            Self::WorkflowStatus => "agent workflow-status ",
        }
    }
}

pub(crate) fn help(topic: Topic) -> &'static str {
    match topic {
        Topic::Top => {
            "oxidevault-cli: give a command the values a project needs, after approval in OxideVault

Usage:
  oxidevault-cli <command> [options]

Commands:
  setup    Pair this terminal and bind the project's aliases in OxideVault
  status   Report the desktop, local access, vault, pair and each alias
  check    Check the template and report each alias as ready or missing
  run      Run a command with the template's values after approval
  pair     Pair this terminal with OxideVault
  agent    Purpose-limited lookups: workflow-status

Options:
  -h, --help   Show this help, or the help of one command
  --version    Show the version

First time:
  1. In OxideVault, open Local access, enable it for the vault and choose Pair terminal.
  2. In the project folder, run: oxidevault-cli setup
  3. Approve a command that prints the project folder: oxidevault-cli run -- /bin/pwd

Example:
  oxidevault-cli run -- cargo test
"
        }
        Topic::Check => {
            "Usage:
  oxidevault-cli check [--offline] [--env <name>]

Check the template in the working directory and report each alias as ready or missing.

Options:
  --offline      Check the syntax only and contact nothing
  --env <name>   Read .env.oxidevault.<name> and use that environment's bindings
  -h, --help     Show this help

Exit status: 0 when the template is valid, 2 for an invalid template or option,
3 when an alias is missing.

Example:
  oxidevault-cli check --offline
"
        }
        Topic::Status => {
            "Usage:
  oxidevault-cli status [--json] [--env <name>]

Report, in this order: desktop, access, vault, pair, then each alias of the template.

Options:
  --json         Print one JSON object with the same facts
  --env <name>   Read .env.oxidevault.<name> and use that environment's bindings
  -h, --help     Show this help

Exit status: 0 when everything is ready, 2 for an invalid template or option,
3 when the desktop, local access, the vault, the pair or an alias is not ready.

Example:
  oxidevault-cli status --json
"
        }
        Topic::Setup => {
            "Usage:
  oxidevault-cli setup [--env <name>]

Check the template, pair this terminal if needed, show the project in OxideVault and
report each alias as it becomes ready. Press Ctrl-C to stop waiting.

Options:
  --env <name>   Read .env.oxidevault.<name> and use that environment's bindings
  -h, --help     Show this help

Example:
  oxidevault-cli setup
"
        }
        Topic::Pair => {
            "Usage:
  oxidevault-cli pair

Pair this terminal with OxideVault. First click \"Pair terminal\" in the Local access
screen of the desktop, then compare and enter the code in your interactive terminal.

Options:
  -h, --help   Show this help

Example:
  oxidevault-cli pair
"
        }
        Topic::Run => {
            "Usage:
  oxidevault-cli run [--env <name>] -- <command> [args...]

Ask OxideVault to approve one release of the template's values, then run the command
with them in its environment. The exit status is the command's own.

The command receives a minimal environment: PATH=/usr/bin:/bin:/usr/sbin:/sbin, the
caller's HOME, TMPDIR, TERM, LANG, LC_ALL and LC_CTYPE, and the template's keys.

Options:
  --env <name>   Read .env.oxidevault.<name> and use that environment's bindings.
                 Place it before the -- separator.
  -h, --help     Show this help

Example:
  oxidevault-cli run --env staging -- /bin/pwd
"
        }
        Topic::Agent => {
            "Usage:
  oxidevault-cli agent workflow-status --binding <alias> --ref <40-hex-sha>

Purpose-limited lookups. Each one asks for approval in OxideVault and returns only
its result.

Options:
  -h, --help   Show this help

Example:
  oxidevault-cli agent workflow-status --help
"
        }
        Topic::WorkflowStatus => {
            "Usage:
  oxidevault-cli agent workflow-status --binding <alias> --ref <40-hex-sha>

Ask for the status of the workflow configured on that binding for one commit. Prints
one JSON object with status, conclusion and, when a job failed, failed_job.

Options:
  --binding <alias>     The workflow binding of this project
  --ref <40-hex-sha>    The full commit hash
  -h, --help            Show this help

Example:
  oxidevault-cli agent workflow-status --binding ci_status --ref 0123456789abcdef0123456789abcdef01234567
"
        }
    }
}

/// Write one guidance line to stderr. A closed stderr never changes a command's result.
#[cfg(target_os = "macos")]
pub(crate) fn note(text: &str) {
    let _ = writeln!(io::stderr().lock(), "{text}");
}

/// The local access directory: the profile the desktop and this client share.
pub(crate) fn access_root() -> Option<PathBuf> {
    std::env::var_os("OXIDEVAULT_ACCESS_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|dir| PathBuf::from(dir).join(".oxidevault")))
        .filter(|dir| dir.is_absolute())
}

fn socket_path() -> String {
    access_root().map_or_else(
        || "unknown, because neither OXIDEVAULT_ACCESS_DIR nor HOME names an absolute folder".to_owned(),
        |root| root.join("ipc").join(SOCKET).display().to_string(),
    )
}

/// The next step for a state reported by the desktop or found on the way to it.
pub(crate) fn next_step(code: Code) -> Option<String> {
    let text = match code {
        Code::Unpaired => "Next step: run `oxidevault-cli setup` in this folder, or `oxidevault-cli pair`.",
        Code::MissingBinding => {
            "Next step: bind the aliases under this project in the Local access screen of OxideVault, \
             or run `oxidevault-cli setup`."
        }
        Code::Unavailable => {
            return Some(format!(
                "Next step: open OxideVault and enable local access for the vault.\n\
                 Local access socket: {}\n\
                 Inside a coding tool's sandbox, allow that socket path in the tool's settings.",
                socket_path()
            ));
        }
        Code::Locked => "Next step: unlock the vault in OxideVault, then run this again.",
        Code::Suspended => {
            "Next step: resume local access in the Local access screen of OxideVault, then run this again."
        }
        Code::Disabled => {
            "Next step: enable local access in the Local access screen of OxideVault, then run this again."
        }
        Code::Busy => "Next step: answer the earlier request in OxideVault, then run this again.",
        Code::Denied => {
            "The request was denied in OxideVault. Next step: run this again and choose Allow once to let it proceed."
        }
        Code::Cancelled => "The request was cancelled before a decision. Next step: run this again.",
        Code::Expired => "The request timed out after 60 seconds. Next step: run this again and answer in OxideVault.",
        Code::PlanChanged | Code::BindingChanged => {
            "The project or a binding changed since the request, so a new approval is needed. \
             Next step: run this again."
        }
        Code::InvalidTemplate => {
            "Next step: correct the project template. Each line is KEY=value or KEY={{alias}}. \
             `oxidevault-cli check --offline` names the line."
        }
        Code::UnsupportedVersion => {
            "The CLI and desktop builds differ. Next step: rebuild or update both so they match."
        }
        Code::WrongCapability => "Next step: pair this terminal again with `oxidevault-cli pair`.",
        Code::DeliveryUnknown | Code::Replay => {
            "Next step: check Activity in the Local access screen of OxideVault, then run this again."
        }
        _ => return None,
    };
    Some(text.to_owned())
}

/// Name the aliases that are not bound and where to bind them.
#[cfg(target_os = "macos")]
pub(crate) fn missing(aliases: &[&str], environment: Option<&str>) -> String {
    let scope = environment.map_or_else(String::new, |name| format!(" (environment {name})"));
    if aliases.is_empty() {
        return format!(
            "This project{scope} is not added in OxideVault yet.\nNext step: run `oxidevault-cli setup` in this \
             folder, or add the project in the Local access screen of OxideVault."
        );
    }
    format!(
        "Not bound: {}.\nNext step: bind them under this project{scope} in the Local access screen of \
         OxideVault, or run `oxidevault-cli setup`.",
        aliases.join(", ")
    )
}

/// `setup` showed the project, and the desktop still does not know it after the time a
/// request to add it stays open.
#[cfg(target_os = "macos")]
pub(crate) fn not_added(environment: Option<&str>) -> String {
    let scope = environment.map_or_else(String::new, |name| format!(" (environment {name})"));
    format!(
        "This project{scope} is not added in OxideVault yet.\nNext step: run `oxidevault-cli setup` again and \
         choose Add in OxideVault, or add the folder in the Local access screen of OxideVault."
    )
}

pub(crate) fn template_syntax(file: &str) -> String {
    format!("Next step: correct that line in {file}. Each line is KEY=value or KEY={{{{alias}}}}.")
}

pub(crate) fn template_absent(file: &str) -> String {
    format!(
        "Next step: run this in the project folder, or create {file} there with one line per value, \
         such as API_TOKEN={{{{api_token}}}}."
    )
}

pub(crate) const ENVIRONMENT_RULE: &str = "An environment name is 1 to 32 characters: lowercase letters, digits, '-' and '_', \
     starting with a letter or digit.";

#[cfg(target_os = "macos")]
pub(crate) const NO_PAIRING_WINDOW: &str = "No pairing window is open for a terminal. Next step: in OxideVault, open Local access and click \
     \"Pair terminal\", then run this again.";

#[cfg(target_os = "macos")]
pub(crate) const CODE_MISMATCH: &str =
    "The code did not match. Next step: run this again and type the code shown in OxideVault.";
