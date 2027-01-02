//! Help text and the next step for each state a person can reach.
//!
//! Guidance is written to stderr. Results that a tool parses stay on stdout. No text
//! here is built from a field value or a literal template value: only alias names, the
//! template file name, the environment name and the local access socket path appear.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]

#[cfg(target_os = "macos")]
use std::io::{self, Write as _};
#[cfg(target_os = "macos")]
use std::path::Path;

use oxidevault_access::protocol::Code;
#[cfg(target_os = "macos")]
use oxidevault_access::protocol::MAX_LISTED_NAME;
#[cfg(target_os = "macos")]
use oxidevault_access::terminal_client::Unreachable;

/// What a person does after a state that is not ready: an optional explanation, the one
/// next step, and a hint only where the cause is known. It goes to stderr as lines that
/// start `Next:` and `Hint:`, and its next step is the `next_step` of a `--json` document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Guidance {
    /// Explanation lines printed before `Next:`.
    pub(crate) note: Option<String>,
    /// One command or one desktop action, starting in lower case so it reads after `Next:`.
    pub(crate) next: String,
    /// Continuation lines are indented by six spaces so they align under the text.
    pub(crate) hint: Option<String>,
}

/// The continuation indent of `Next:` and `Hint:` text, as wide as the label.
const HANG: &str = "      ";
/// The widest line of guidance, in columns.
fn width_limit() -> usize {
    use std::io::IsTerminal as _;
    let err = std::io::stderr();
    if !err.is_terminal() {
        return 80;
    }
    terminal_size::terminal_size_of(err).map_or(80, |(w, _)| usize::from(w.0).min(80))
}
pub(crate) fn fit_error(text: &str) -> String {
    let safe = text
        .split('\n')
        .map(oxidevault_access::sanitize::single_line)
        .collect::<Vec<_>>()
        .join("\n");
    use std::io::IsTerminal as _;
    if std::io::stderr().is_terminal() {
        oxidevault_access::view::wrap(&safe, width_limit())
    } else {
        safe
    }
}

/// Break `text` at spaces into lines that start with `first` or `indent`. A word wider than
/// the line stays whole on a line of its own.
fn wrap(first: &str, indent: &str, text: &str) -> String {
    let mut out = String::new();
    let mut line = first.to_owned();
    let mut empty = true;
    let limit = width_limit();
    for word in text.split_whitespace() {
        let width = oxidevault_access::view::width(&line) + usize::from(!empty) + oxidevault_access::view::width(word);
        if !empty && width > limit {
            out.push_str(&line);
            out.push('\n');
            line = indent.to_owned();
            empty = true;
        }
        if !empty {
            line.push(' ');
        }
        line.push_str(word);
        empty = false;
    }
    out.push_str(&line);
    out.push('\n');
    out
}

impl Guidance {
    pub(crate) fn new(next: impl Into<String>) -> Self {
        Self {
            note: None,
            next: next.into(),
            hint: None,
        }
    }

    pub(crate) fn note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub(crate) fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The lines for stderr, each ended by a line feed and none wider than 80 columns.
    /// `Next:` and `Hint:` text continues under itself, six columns in. A hint line that
    /// follows a line feed starts its own paragraph, so a long path stays whole on one line.
    pub(crate) fn lines(&self) -> String {
        let mut text = String::new();
        if let Some(note) = &self.note {
            text.push_str(&wrap("", "", note));
        }
        text.push_str(&wrap("Next: ", HANG, &self.next));
        if let Some(hint) = &self.hint {
            for (at, paragraph) in hint.split('\n').enumerate() {
                text.push_str(&wrap(if at == 0 { "Hint: " } else { HANG }, HANG, paragraph));
            }
        }
        fit_error(&text)
    }

    /// The next step as one sentence for a `--json` document.
    pub(crate) fn sentence(&self) -> String {
        let mut chars = self.next.chars();
        chars
            .next()
            .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
    }
}

/// Printed once before a request that waits for a decision in the desktop. The same plain
/// line is used with and without a terminal, so a captured log shows why a command paused.
#[cfg(target_os = "macos")]
pub(crate) const WAITING: &str = "Waiting for approval in OxideVault (60 s)…";

/// How long a request goes unanswered before [`WAITING`] is printed. A request a timed approval
/// covers is answered at once and prints nothing.
#[cfg(target_os = "macos")]
pub(crate) const WAITING_AFTER: std::time::Duration = std::time::Duration::from_millis(400);

/// Socket file name inside the `ipc` folder of the local access directory. The transport
/// keeps its own copy private; this one is only ever printed.
const SOCKET: &str = "broker.sock";

#[derive(Clone, Copy)]
pub(crate) enum Topic {
    Top,
    Watch,
    Completions,
    Check,
    Scan,
    Status,
    Git,
    Diagnose,
    Describe,
    Projects,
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
            Self::Watch => "watch ",
            Self::Completions => "completions ",
            Self::Top => "",
            Self::Check => "check ",
            Self::Scan => "scan ",
            Self::Status => "status ",
            Self::Git => "git-credential ",
            Self::Diagnose => "diagnose ",
            Self::Describe => "describe ",
            Self::Projects => "projects ",
            Self::Setup => "setup ",
            Self::Pair => "pair ",
            Self::Run => "run ",
            Self::Agent => "agent ",
            Self::WorkflowStatus => "agent workflow-status ",
        }
    }
}

/// Every example below runs under the minimal child environment: it names an absolute
/// program in a folder of the fixed `PATH` and needs nothing from the caller's `PATH`.
pub(crate) fn help(topic: Topic) -> &'static str {
    match topic {
        Topic::Watch => {
            "Usage: oxidevault-cli watch\nShow this terminal’s requests, projects, approvals and activity. Read only. Press q to quit.\n"
        }
        Topic::Completions => {
            "Usage: oxidevault-cli completions <bash|zsh|fish>\nPrint a completion script for your shell.\n"
        }
        Topic::Top => {
            "oxidevault-cli: give a command the values a project needs, after approval in OxideVault

Usage:
  oxidevault-cli <command> [options]

Commands:
  setup      Pair this terminal and bind the project's aliases in OxideVault
  status     Report the desktop, local access, vault, pair and each alias
  diagnose   Check each step from this terminal to the project, with one next step
  describe   List each key of the template with its purpose and state
  check      Check the template and report each alias as ready or not bound
  scan       Check files or a command offline, or ask for an exact desktop scan
  git-credential  Serve Git over HTTPS or print reversible setup instructions
  projects   List the projects bound in the open vault
  run        Run a command with the template's values after approval
  pair       Pair this terminal with OxideVault
  watch      Open a read-only view of this terminal’s activity
  completions  Print completions for bash, zsh or fish
  agent      Texts for a coding agent, and lookups limited to one purpose

Options:
  -h, --help   Show this help, or the help of one command
  --version    Show the version

Environment:
  OXIDEVAULT_CLIENT=<label>   Pair and act as this named client, one per terminal session

First time:
  1. In OxideVault, open Local access, enable it for the vault and choose Pair terminal.
  2. In the project folder, run: oxidevault-cli setup
  3. Approve a command that prints the project folder: oxidevault-cli run -- /bin/pwd

Example:
  oxidevault-cli run -- /bin/sh -c 'test -n \"$API_TOKEN\" && echo API_TOKEN is set'
"
        }
        Topic::Scan => {
            "Usage:
  oxidevault-cli scan [--home] [--json]
  oxidevault-cli scan --command [--json]
  oxidevault-cli scan --exact [--env NAME] [--json]

By default, check the working tree, project agent settings and staged Git
changes offline. Read up to 1 MiB per file. Report skips and
one-based lines without excerpts. Git internals and links are skipped.
Exit 0 means no findings in checked text, 6 means findings and 5 means an
incomplete traversal. Container notes cover simple root .dockerignore rules.

Options:
  --exact      Request one comparison with bound values on the paired Mac
  --env NAME   Select a named environment for --exact
  --home       Also check supported Claude and Codex settings and .mcp.json
  --command    Read one UTF-8 command from stdin, up to 65536 bytes
  --hook HOST  Read one offline hook event for claude-code or codex
  --json       Print one JSON document (unavailable with --hook)
  -h, --help   Show this help

With --exact, run from the bound project root. Only regular working files
are selected, including hidden and ignored files. Links, special files
and Git internals are excluded. No staged blobs or extra home files are read.
One request allows 1–512 files, 32 KiB of encoded paths and 16 MiB of data.
Review the request in OxideVault. Only the desktop shows matches. Exit 0
means the receipt is valid. Check its skip and exclusion counts. Values
shorter than 20 bytes are omitted from comparison.

For --command, pipe input or finish with EOF (Ctrl-D on a new terminal line).
The check does not run the command, expand variables or contact the desktop.
Arguments start at 1 for the program. Exit 6 means a finding or a command
that could not be checked. Exit 0 only means no known pattern was found.
Use oxidevault-cli run with bound values. Keep secrets out of shell history.

Hook usage:
  oxidevault-cli scan --hook HOST

Send one PreToolUse Bash JSON event on stdin, up to 1 MiB.
A clean check is silent. Refusals exit 2 and write
one warning to stderr. The host may keep the input in session history.
This checks only the supplied event and installs no hooks.
For optional settings and their limits, run oxidevault-cli agent show hooks.

Example:
  printf '%s\\n' 'git status' | oxidevault-cli scan --command
"
        }
        Topic::Check => {
            "Usage:
  oxidevault-cli check [--offline] [--env <name>]

Check the template in the working directory and report each alias as ready or not bound.

Options:
  --offline      Check the syntax only and contact nothing
  --env <name>   Read .env.oxidevault.<name> and use that environment's bindings
  -h, --help     Show this help

Exit status: 0 when the template is valid, 2 for an invalid template or option,
3 when an alias is not bound.

Example:
  oxidevault-cli check --offline
"
        }
        Topic::Status => {
            "Usage:
  oxidevault-cli status [--json] [--all | --env <name>]

Report, in this order: desktop, local access, vault, this terminal, then each alias of
the template. The result goes to stdout. Next steps and hints go to stderr.

Options:
  --json         Print exactly one JSON document, in every state. It is indented on a
                 terminal and on one line when piped.
  --all          Report every environment the folder declares: .env.oxidevault and
                 each .env.oxidevault.<name>
  --env <name>   Read .env.oxidevault.<name> and use that environment's bindings
  -h, --help     Show this help

Environment:
  OXIDEVAULT_CLIENT=<label>   Report for this named client
  NO_COLOR                    Never use colour

Exit status: 0 when everything is ready, 2 for an invalid template or option,
3 when the desktop, local access, the vault, the pair or an alias is not ready.

Example:
  oxidevault-cli status --json
"
        }
        Topic::Git => {
            "Usage:
  oxidevault-cli git-credential <get|store|erase>
  oxidevault-cli git-credential setup <host[:port]>

Check that Clients lists your terminal as a person. Bind an HTTPS host to an
entry in the desktop. An explicit port is part of the binding.
Setup prints instructions and undo steps. It changes no settings.
Review the affected checkouts and run oxidevault-cli diagnose --git <host[:port]>
after applying the change. Check again after any Git configuration changes.

Git ends its request with a blank line or EOF. A person must approve each
request. The requesting program receives the credential. The host and optional
path come from the requester and cannot prove which operation is in progress.
Denied and unbound requests return no fields. Git may try another helper.
Store and erase discard their input. Never invoke get to display a credential.

Options:
  -h, --help   Show this help

Example:
  oxidevault-cli git-credential setup git.example.test
"
        }
        Topic::Diagnose => {
            "Usage:
  oxidevault-cli diagnose --git <host[:port]>
  oxidevault-cli diagnose [--json] [--skill-build <id>] [-- <program>]

Check each step from this terminal to the project: the desktop, the protocol, the
build, the pairing, the vault, the project, the template and the search path. The
first failed check gives one next step. Prints no value and contacts no network host.
`doctor` is the same command.

Options:
  --json               Print exactly one JSON document
  --git <host[:port]>  Check only HTTPS helper order in this repository
  --skill-build <id>   Say whether a skill text with this build came from this CLI
  -- <program>         Also check that the program's interpreter can start in the
                       environment that `run` gives it. Nothing is started.
  -h, --help           Show this help

Environment:
  OXIDEVAULT_CLIENT=<label>   Check as this named client

Exit status: 0 when no check failed. Otherwise the status of the first failed check:
2 for a template, folder or option, 3 when the desktop, the pair, the vault, the
project or an alias is not ready, 5 for a version, build or interpreter.

Example:
  oxidevault-cli diagnose -- /bin/pwd
"
        }
        Topic::Describe => {
            "Usage:
  oxidevault-cli describe [--env <name>] [--json]

List each key of the template: whether it comes from the vault or is a literal, its
alias, its purpose and whether it is ready. The purpose is the comment on the line
above the key. Prints no value, not even a literal. Needs a paired terminal and an
unlocked vault, and asks for no approval.

Options:
  --env <name>   Read .env.oxidevault.<name> and use that environment's bindings
  --json         Print exactly one JSON document
  -h, --help     Show this help

Environment:
  OXIDEVAULT_CLIENT=<label>   Ask as this named client

Exit status: 0 when the keys were listed, ready or not, 2 for an invalid template or
option, 3 when the desktop, the pair or the vault is not ready.

Example:
  oxidevault-cli describe --json
"
        }
        Topic::Projects => {
            "Usage:
  oxidevault-cli projects [--json]

List every project folder and environment bound in the open vault, with how many of
its aliases are ready. Names and states only, never a value. Needs a paired terminal.

Options:
  --json       Print exactly one JSON document: projects, truncated and, when the
               desktop refuses, error and next_step
  -h, --help   Show this help

Environment:
  OXIDEVAULT_CLIENT=<label>   List as this named client

Example:
  oxidevault-cli projects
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

Environment:
  OXIDEVAULT_CLIENT=<label>   Pair as this named client and keep its own token file

Example:
  oxidevault-cli setup
"
        }
        Topic::Pair => {
            "Usage:
  oxidevault-cli pair [--agent]

Pair this terminal with OxideVault. First click \"Pair terminal\" in the Local access
screen of the desktop, then compare and enter the code in your interactive terminal.

Options:
  --agent      Ask for a pairing that a coding agent uses. OxideVault shows it on the
               card and you confirm it. `run` then always masks both output streams.
  -h, --help   Show this help

Environment:
  OXIDEVAULT_CLIENT=<label>   Pair as this named client: 1 to 32 characters of a-z,
                              0-9, '-' and '_'. Its token file is kept apart from
                              the default one, so sessions do not share a pair.

Example:
  OXIDEVAULT_CLIENT=editor oxidevault-cli pair
"
        }
        Topic::Run => {
            "Usage:
  oxidevault-cli run [--env <name>] [--mask | --no-mask] -- <command> [args...]

Ask OxideVault to approve one release of the template's values, then run the command
with them in its environment. The exit status is the command's own. Standard error says
whether you approved the request or an active grant covered it.

The command receives a minimal environment: PATH=/usr/bin:/bin:/usr/sbin:/sbin, HOME
from the account database (never from your environment), your TMPDIR when it is a private
folder you own, your TERM, LANG, LC_ALL and LC_CTYPE when they are plain names, and the
template's keys.

When an output stream is not a terminal, each bound value in it is replaced with
[masked], also in its common encoded forms. This catches accidents. It does not stop a
program that transforms a value or writes it to a file.

Options, placed before the -- separator:
  --env <name>   Read .env.oxidevault.<name> and use that environment's bindings.
  --mask         Mask both streams and give the command no terminal.
                 A worker stops the command group if the launcher dies.
  --no-mask      Mask nothing. Refused for a pairing that an agent uses.
  -h, --help     Show this help

Environment:
  OXIDEVAULT_CLIENT=<label>   Ask as this named client

Example:
  oxidevault-cli run --env staging -- /bin/sh -c 'test -n \"$API_TOKEN\" && echo API_TOKEN is set'
"
        }
        Topic::Agent => {
            "Usage:
  oxidevault-cli agent show <skill | instructions | hooks>
  oxidevault-cli agent workflow-status --binding <alias> --ref <40-hex-sha>

`show` prints a text for a coding agent and writes no file. The skill is named
run-with-oxidevault. Keep it in your own skill folder, not in a project, where a change
to the repository could rewrite it. The instructions are a few lines for a file that
the agent already reads.

`show hooks` prints optional Claude Code and Codex settings. It installs nothing.
A command may remain in session history even when a hook blocks it.

`workflow-status` asks for approval in OxideVault and returns only its result.

Options:
  -h, --help   Show this help

Example:
  oxidevault-cli agent show skill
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

/// Write the guidance lines to stderr. A closed stderr never changes a command's result.
#[cfg(target_os = "macos")]
pub(crate) fn show(guidance: &Guidance) {
    let _ = io::stderr().lock().write_all(guidance.lines().as_bytes());
}

/// Write one guidance line to stderr. A closed stderr never changes a command's result.
#[cfg(target_os = "macos")]
pub(crate) fn note(text: &str) {
    let _ = writeln!(io::stderr().lock(), "{}", fit_error(text));
}

/// The local access directory: the profile the desktop and this client share.
pub(crate) use oxidevault_access::view::access_root;

/// The socket path to print, or the reason there is none.
pub(crate) fn socket_path() -> String {
    access_root().map_or_else(
        || "unknown, because neither OXIDEVAULT_ACCESS_DIR nor HOME names an absolute folder".to_owned(),
        |root| root.join("ipc").join(SOCKET).display().to_string(),
    )
}

/// The next step for a state reported by the desktop or found on the way to it.
pub(crate) fn next_step(code: Code) -> Option<Guidance> {
    let guidance = match code {
        Code::Unpaired => Guidance::new("run `oxidevault-cli setup` in this folder, or `oxidevault-cli pair`."),
        Code::MissingBinding => Guidance::new(
            "bind the aliases under this project in the Local access screen of OxideVault, \
             or run `oxidevault-cli setup`.",
        ),
        Code::Unavailable => Guidance::new("open OxideVault, unlock the vault and check that local access is on.")
            .hint(format!(
                "inside a coding tool's sandbox, allow this socket path in the tool's settings:\n{}",
                socket_path()
            )),
        Code::Locked => Guidance::new("unlock the vault in OxideVault, then run this again."),
        Code::Suspended => {
            Guidance::new("resume local access in the Local access screen of OxideVault, then run this again.")
        }
        Code::Disabled => {
            Guidance::new("enable local access in the Local access screen of OxideVault, then run this again.")
        }
        Code::Busy => Guidance::new(
            "answer a waiting request in OxideVault, then run this again. It holds one request per client \
             and eight in total.",
        ),
        Code::Denied => {
            Guidance::new("stop here. Do not retry the denied request.").note("The request was denied in OxideVault.")
        }
        Code::Cancelled => Guidance::new("run this again.").note("The request was cancelled."),
        Code::Expired => Guidance::new("run this again and answer in OxideVault.")
            .note("The request was not answered in time. OxideVault may have been busy with another request."),
        Code::PlanChanged | Code::BindingChanged => Guidance::new("run this again.")
            .note("The project or a binding changed since the request, so a new approval is needed."),
        Code::InvalidTemplate => Guidance::new(
            "correct the project template. Each line is KEY=value or KEY={{alias}}. \
             `oxidevault-cli check --offline` names the line.",
        ),
        Code::UnsupportedVersion => {
            Guidance::new("rebuild or update both so they match.").note("The CLI and desktop builds differ.")
        }
        Code::WrongCapability => Guidance::new("pair this terminal again with `oxidevault-cli pair`."),
        Code::DeliveryUnknown | Code::Replay => {
            Guidance::new("check Activity in the Local access screen of OxideVault, then run this again.")
        }
        _ => return None,
    };
    Some(guidance)
}

/// A wait for a person: seconds under a minute, otherwise minutes rounded up.
#[cfg(target_os = "macos")]
pub(crate) fn wait_text(seconds: u32) -> String {
    if seconds < 60 {
        format!("{seconds} s")
    } else {
        format!("{} min", seconds.div_ceil(60))
    }
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
/// The message of a refusal that states a wait. Every line stays within 80 columns for the
/// longest wait the protocol allows.
///
#[cfg(target_os = "macos")]
pub(crate) fn wait_message(code: Code, seconds: u32) -> String {
    let wait = wait_text(seconds);
    match code {
        Code::Declined => format!("declined on the desktop; this folder can ask again in {wait}"),
        Code::ClientLimited => format!("too many requests from this client; try again in {wait}"),
        _ => format!("client paused after denials or no answer; try again in {wait}"),
    }
}

/// The one next step of a refusal that states a wait.
#[cfg(target_os = "macos")]
pub(crate) fn wait_next(code: Code) -> Guidance {
    match code {
        Code::Declined => Guidance::new("wait, then run `oxidevault-cli setup` in this folder to ask again."),
        Code::ClientLimited => Guidance::new("wait, then run this again, with fewer requests at once."),
        _ => Guidance::new("wait, or choose Resume for this client in OxideVault. Then run this again."),
    }
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
/// The message of a version refusal. Without the desktop's version, the desktop is older.
///
#[cfg(target_os = "macos")]
pub(crate) fn version_message(desktop: Option<u32>) -> String {
    let own = oxidevault_access::protocol::VERSION;
    match desktop {
        Some(desktop) => format!("this CLI speaks version {own} and the desktop speaks version {desktop}"),
        None => format!("this CLI speaks version {own} and the desktop is older"),
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn same_release() -> Guidance {
    Guidance::new("use the CLI and the desktop from the same release.")
}

/// Name the aliases that are not bound and where to bind them.
#[cfg(target_os = "macos")]
pub(crate) fn missing(aliases: &[&str], environment: Option<&str>) -> Guidance {
    let scope = environment.map_or_else(String::new, |name| format!(" (environment {name})"));
    if aliases.is_empty() {
        return Guidance::new(
            "run `oxidevault-cli setup` in this folder, or add the project in the Local access screen of OxideVault.",
        )
        .note(format!("This project{scope} is not added in OxideVault yet."));
    }
    Guidance::new(format!(
        "bind them under this project{scope} in the Local access screen of OxideVault, or run \
         `oxidevault-cli setup`."
    ))
    .note(format!("Not bound: {}.", aliases.join(", ")))
}

/// `setup` showed the project, and the desktop still does not know it after the time a
/// request to add it stays open.
#[cfg(target_os = "macos")]
pub(crate) fn not_added(environment: Option<&str>) -> Guidance {
    let scope = environment.map_or_else(String::new, |name| format!(" (environment {name})"));
    Guidance::new(
        "run `oxidevault-cli setup` again and choose Add in OxideVault, or add the folder in the Local access \
         screen of OxideVault.",
    )
    .note(format!("This project{scope} is not added in OxideVault yet."))
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
/// The next step for a connection that failed, from what was observed. `failed` is the path
/// that did not pass this client's own check.
///
#[cfg(target_os = "macos")]
pub(crate) fn unreachable(reason: Unreachable, failed: Option<&Path>) -> Guidance {
    match reason {
        // A socket can be left behind while the app is open with local access off.
        Unreachable::NoSocket | Unreachable::NoListener => {
            Guidance::new("open OxideVault, unlock the vault and turn local access on.")
        }
        Unreachable::Refused(number) => Guidance::new(
            "if this command runs inside a coding tool's sandbox, allow this one socket path in the tool's \
             settings. Otherwise check the owner and the permissions of the path.",
        )
        .note(format!("The system refused access to the socket (error {number})."))
        .hint(format!("the socket path is\n{}", socket_path())),
        Unreachable::NotPrivate => Guidance::new(
            "check the owner and the permissions of this path and of the folders above it. Nothing was changed.",
        )
        .hint(format!(
            "the path that failed the check is\n{}",
            failed.map_or_else(socket_path, |path| path.display().to_string())
        )),
        Unreachable::Other => Guidance::new("run this again, and report it if it happens again."),
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn pairing_unreadable(folder: &Path) -> Guidance {
    Guidance::new("check the owner and the permissions of `terminal.pair` in this folder. Nothing was changed.")
        .hint(format!("the folder is\n{}", folder.display()))
}

#[cfg(target_os = "macos")]
pub(crate) fn nested(folder: &str) -> Guidance {
    Guidance::new("run this in the folder that holds the template.").hint(format!("the folder is\n{folder}"))
}

#[cfg(target_os = "macos")]
pub(crate) fn project_paused() -> Guidance {
    Guidance::new("resume this project in the Local access screen of OxideVault, then run this again.")
}

#[cfg(target_os = "macos")]
pub(crate) fn program_absent() -> Guidance {
    Guidance::new("name an executable file by its path, or one that is on your PATH.")
}

#[cfg(target_os = "macos")]
pub(crate) fn interpreter_missing() -> Guidance {
    Guidance::new("run a wrapper script for /bin/sh that starts the interpreter by its full path.")
}

/// The same step for a launch, which has no row that names the interpreter.
#[cfg(target_os = "macos")]
pub(crate) fn interpreter_needed(name: &str) -> Guidance {
    Guidance::new(format!(
        "this program needs {name}. Run a wrapper script for /bin/sh that starts {name} by its full path."
    ))
}

/// The refusal of `--no-mask`. The answer says only that the capability is wrong, and an
/// agent's pairing is the reason a terminal's launch has for it.
#[cfg(target_os = "macos")]
pub(crate) fn always_masked(mut failure: crate::Failure) -> crate::Failure {
    failure.message = "this pairing is an agent's and always masks its output".to_owned();
    failure.with_next(Guidance::new("run this again without --no-mask."))
}

#[cfg(target_os = "macos")]
pub(crate) fn skill_differs() -> Guidance {
    Guidance::new("replace the skill text with the one from this build of the CLI.")
}

pub(crate) fn template_syntax(file: &str) -> Guidance {
    Guidance::new(format!(
        "correct that line in {file}. Each line is KEY=value or KEY={{{{alias}}}}."
    ))
}

pub(crate) fn template_absent(file: &str) -> Guidance {
    Guidance::new(format!(
        "run this in the project folder, or create {file} there with one line per value, \
         such as API_TOKEN={{{{api_token}}}}."
    ))
}

#[cfg(target_os = "macos")]
pub(crate) fn template_unreadable(file: &str) -> Guidance {
    Guidance::new(format!(
        "check the owner and the permissions of {file} in this folder. Nothing was changed."
    ))
}

#[cfg(target_os = "macos")]
pub(crate) fn name_too_long(file: &str) -> Guidance {
    Guidance::new(format!(
        "shorten that name in {file} to {MAX_LISTED_NAME} bytes or less."
    ))
}

pub(crate) fn template_irregular(file: &str) -> Guidance {
    Guidance::new(format!(
        "place a regular template file named {file} in the project folder."
    ))
}

pub(crate) fn environment_rule() -> Guidance {
    Guidance::new(
        "choose a name of 1 to 32 characters: lowercase letters, digits, '-' and '_', starting with a letter or digit.",
    )
}

pub(crate) fn client_rule() -> Guidance {
    Guidance::new(
        "set OXIDEVAULT_CLIENT to 1 to 32 characters: lowercase letters, digits, '-' and '_', starting with a \
         letter or digit, or unset it.",
    )
}

#[cfg(target_os = "macos")]
pub(crate) fn no_pairing_window() -> Guidance {
    Guidance::new("in OxideVault, open Local access and click \"Pair terminal\", then run this again.")
        .note("No pairing window is open for a terminal.")
}

#[cfg(target_os = "macos")]
pub(crate) fn code_mismatch() -> Guidance {
    Guidance::new("run this again and type the code shown in OxideVault.").note("The code did not match.")
}
