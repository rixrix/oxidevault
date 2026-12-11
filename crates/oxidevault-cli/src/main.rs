//! Public terminal interface for project templates and attended local vault access.
//!
//! Results that a tool parses are written to stdout. Guidance, the waiting line and
//! failures are written to stderr. Exit statuses: 0 the command completed, 2 invalid
//! input or template, 3 unavailable bindings or session, 4 denied, cancelled or expired,
//! 5 transport, launch or provider failure.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-1] [FR-2] [FR-4] [FR-5] [FR-9] [FR-10]

#[cfg(target_os = "macos")]
mod client;
mod guide;
#[cfg(target_os = "macos")]
mod run;
#[cfg(target_os = "macos")]
mod status;

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

use oxidevault_access::protocol::Code;
use oxidevault_access::template::{self, Template};

use guide::Topic;

struct Failure {
    status: u8,
    message: String,
    /// What the person does next. Printed on stderr after the message.
    next: Option<String>,
    #[cfg(target_os = "macos")]
    remote: Option<Code>,
}

impl Failure {
    fn local(status: u8, message: &str) -> Self {
        Self {
            status,
            message: message.into(),
            next: None,
            #[cfg(target_os = "macos")]
            remote: None,
        }
    }
    fn input(message: &str) -> Self {
        Self::local(2, message)
    }
    fn usage(topic: Topic, message: &str) -> Self {
        Self::input(message).with_next(format!("Run `oxidevault-cli {}--help` for usage.", topic.command()))
    }
    fn transport() -> Self {
        Self::local(5, "local protocol or transport error")
    }
    fn with_next(mut self, next: String) -> Self {
        self.next = Some(next);
        self
    }
    fn remote(code: Code) -> Self {
        let (status, msg) = match code {
            Code::InvalidTemplate | Code::InvalidRequest => (2, "invalid request"),
            Code::Unpaired => (3, "unpaired"),
            Code::WrongCapability => (4, "wrong capability"),
            Code::Locked => (3, "locked"),
            Code::Disabled => (3, "disabled"),
            Code::Suspended => (3, "suspended"),
            Code::Busy => (3, "busy"),
            Code::Unavailable => (3, "desktop unavailable"),
            Code::ResultTooLarge => (5, "result exceeds the local message limit"),
            Code::MissingBinding => (3, "missing binding"),
            Code::Denied => (4, "denied"),
            Code::Expired => (4, "expired"),
            Code::Cancelled => (4, "cancelled"),
            Code::BindingChanged => (4, "binding changed"),
            Code::PlanChanged => (4, "plan changed"),
            Code::NoRun => (5, "no run"),
            Code::NotFoundOrInaccessible => (5, "not found or inaccessible"),
            Code::AuthenticationFailed => (5, "provider authentication failed"),
            Code::PermissionDenied => (5, "provider permission denied"),
            Code::RateLimited => (5, "provider rate limited"),
            Code::ProviderUnavailable => (5, "provider unavailable"),
            Code::Incomplete => (5, "provider result incomplete"),
            Code::Replay => (4, "request already used"),
            Code::DocumentChanged => (4, "document changed"),
            Code::UnsupportedVersion => (5, "unsupported protocol version"),
            Code::DeliveryUnknown => (5, "delivery unknown"),
        };
        Self {
            status,
            message: msg.into(),
            next: guide::next_step(code),
            #[cfg(target_os = "macos")]
            remote: Some(code),
        }
    }
}

/// The template a command reads and the environment its requests carry.
#[cfg_attr(
    not(target_os = "macos"),
    allow(
        dead_code,
        reason = "every command is parsed on each platform and runs only where local access is qualified"
    )
)]
struct Scope {
    environment: Option<String>,
    /// `.env.oxidevault`, or `.env.oxidevault.<name>` for a named environment.
    file: String,
}

#[cfg_attr(
    not(target_os = "macos"),
    allow(
        dead_code,
        reason = "every command is parsed on each platform and runs only where local access is qualified"
    )
)]
enum Command {
    Help(Topic),
    Version,
    Check { offline: bool, scope: Scope },
    Status { json: bool, scope: Scope },
    Setup { scope: Scope },
    Pair,
    Run { scope: Scope, child: Vec<OsString> },
    WorkflowStatus { binding: String, revision: String },
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match parse(&args).and_then(dispatch) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let mut stderr = io::stderr().lock();
            let _ = writeln!(stderr, "oxidevault-cli: {}", err.message);
            if let Some(next) = &err.next {
                let _ = writeln!(stderr, "{next}");
            }
            ExitCode::from(err.status)
        }
    }
}

fn is_help(arg: &OsString) -> bool {
    arg == "--help" || arg == "-h"
}

/// Build the scope from an optional `--env` name. The name is checked here, while the
/// arguments are parsed, so an invalid one never reaches a path, a file or a socket.
fn scope(environment: Option<&OsString>) -> Result<Scope, Failure> {
    let invalid = || Failure::input("invalid environment name").with_next(guide::ENVIRONMENT_RULE.into());
    let environment = match environment {
        None => None,
        Some(name) => Some(name.to_str().ok_or_else(invalid)?.to_owned()),
    };
    let file = template::file_name(environment.as_deref()).ok_or_else(invalid)?;
    Ok(Scope { environment, file })
}

/// Read `--offline`, `--json` and `--env <name>` in any order. A flag the command does
/// not have is an error, and so is a repeated one.
fn options(topic: Topic, args: &[OsString], offline: bool, json: bool) -> Result<(bool, bool, Scope), Failure> {
    let (mut seen_offline, mut seen_json, mut environment) = (false, false, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--offline" && offline && !seen_offline {
            seen_offline = true;
        } else if arg == "--json" && json && !seen_json {
            seen_json = true;
        } else if arg == "--env" && environment.is_none() {
            environment = Some(
                rest.next()
                    .ok_or_else(|| Failure::usage(topic, "--env requires a name"))?,
            );
        } else {
            return Err(Failure::usage(topic, "unknown or repeated option"));
        }
    }
    Ok((seen_offline, seen_json, scope(environment)?))
}

fn parse(args: &[OsString]) -> Result<Command, Failure> {
    let Some((command, rest)) = args.split_first() else {
        return Err(Failure::usage(Topic::Top, "a command is required"));
    };
    let topic = match command.to_str() {
        Some("--help" | "-h") if rest.is_empty() => return Ok(Command::Help(Topic::Top)),
        Some("--version") if rest.is_empty() => return Ok(Command::Version),
        Some("check") => Topic::Check,
        Some("status") => Topic::Status,
        Some("setup") => Topic::Setup,
        Some("pair") => Topic::Pair,
        Some("run") => Topic::Run,
        Some("agent") => Topic::Agent,
        _ => return Err(Failure::usage(Topic::Top, "unknown command or option")),
    };
    match topic {
        Topic::Run => {
            // Everything after the separator belongs to the child, including `--help`.
            let split = rest.iter().position(|arg| arg == "--");
            let own = &rest[..split.unwrap_or(rest.len())];
            if own.iter().any(is_help) {
                return Ok(Command::Help(topic));
            }
            let child = split.map(|at| &rest[at + 1..]).unwrap_or_default();
            if child.is_empty() {
                return Err(Failure::usage(topic, "run requires -- and a command"));
            }
            let (_, _, scope) = options(topic, own, false, false)?;
            Ok(Command::Run {
                scope,
                child: child.to_vec(),
            })
        }
        Topic::Agent => match rest {
            [] => Err(Failure::usage(topic, "agent requires an operation")),
            [operation, rest @ ..] if operation == "workflow-status" => {
                if rest.iter().any(is_help) {
                    return Ok(Command::Help(Topic::WorkflowStatus));
                }
                let [opt_binding, binding, opt_ref, revision] = rest else {
                    return Err(Failure::usage(
                        Topic::WorkflowStatus,
                        "expected --binding <alias> --ref <40-hex-sha>",
                    ));
                };
                if opt_binding != "--binding" || opt_ref != "--ref" {
                    return Err(Failure::usage(
                        Topic::WorkflowStatus,
                        "expected --binding <alias> --ref <40-hex-sha>",
                    ));
                }
                let binding = binding.to_str().ok_or_else(|| Failure::input("invalid binding"))?;
                let revision = revision.to_str().ok_or_else(|| Failure::input("invalid commit"))?;
                if binding.is_empty()
                    || !binding.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
                    || binding.as_bytes()[0].is_ascii_digit()
                    || revision.len() != 40
                    || !revision.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return Err(Failure::usage(
                        Topic::WorkflowStatus,
                        "expected a binding alias and 40-hex commit",
                    ));
                }
                Ok(Command::WorkflowStatus {
                    binding: binding.to_owned(),
                    revision: revision.to_ascii_lowercase(),
                })
            }
            _ if rest.iter().any(is_help) => Ok(Command::Help(topic)),
            _ => Err(Failure::usage(topic, "unknown agent operation")),
        },
        _ if rest.iter().any(is_help) => Ok(Command::Help(topic)),
        Topic::Check => {
            let (offline, _, scope) = options(topic, rest, true, false)?;
            Ok(Command::Check { offline, scope })
        }
        Topic::Status => {
            let (_, json, scope) = options(topic, rest, false, true)?;
            Ok(Command::Status { json, scope })
        }
        Topic::Setup => {
            let (_, _, scope) = options(topic, rest, false, false)?;
            Ok(Command::Setup { scope })
        }
        _ if rest.is_empty() => Ok(Command::Pair),
        _ => Err(Failure::usage(topic, "pair takes no option")),
    }
}

fn dispatch(command: Command) -> Result<(), Failure> {
    let output = &mut io::stdout().lock();
    match command {
        Command::Help(topic) => write!(output, "{}", guide::help(topic)).map_err(|_| Failure::transport()),
        Command::Version => {
            writeln!(output, "oxidevault-cli {}", env!("CARGO_PKG_VERSION")).map_err(|_| Failure::transport())
        }
        Command::Check { offline, scope } => check(offline, &scope, output),
        #[cfg(target_os = "macos")]
        Command::Status { json, scope } => status::status(json, &scope, output),
        #[cfg(target_os = "macos")]
        Command::Setup { scope } => status::setup(&scope, output),
        #[cfg(target_os = "macos")]
        Command::Pair => client::pair(output),
        #[cfg(target_os = "macos")]
        Command::Run { scope, child } => run::launch(&child, &scope),
        #[cfg(target_os = "macos")]
        Command::WorkflowStatus { binding, revision } => {
            use oxidevault_access::protocol::{Operation, ResultBody};
            let op = Operation::WorkflowStatus {
                project: project()?,
                binding,
                revision,
            };
            let mut client = client::Client::authenticated()?;
            guide::note(guide::WAITING);
            let (
                _,
                ResultBody::Workflow {
                    status,
                    conclusion,
                    failed_job,
                },
            ) = client.request(op)?
            else {
                return Err(Failure::transport());
            };
            let mut result = serde_json::json!({"status":status,"conclusion":conclusion});
            if let Some(name) = failed_job {
                result["failed_job"] = name.into();
            }
            writeln!(output, "{result}").map_err(|_| Failure::transport())
        }
        // Local access is offered only where its transport is qualified.
        #[cfg(not(target_os = "macos"))]
        Command::Status { .. }
        | Command::Setup { .. }
        | Command::Pair
        | Command::Run { .. }
        | Command::WorkflowStatus { .. } => Err(Failure::remote(Code::Unavailable)),
    }
}

fn read_template(scope: &Scope) -> Result<Template, Failure> {
    let file = template::open_file(scope.file.as_ref()).map_err(|err| {
        if err.kind() == io::ErrorKind::InvalidInput {
            return Failure::input(&format!("{} must be a regular project file", scope.file)).with_next(format!(
                "Next step: place a regular template file named {} in the project folder.",
                scope.file
            ));
        }
        Failure::input(&format!("cannot open {} in the working directory", scope.file))
            .with_next(guide::template_absent(&scope.file))
    })?;
    Template::read(file).map_err(|e| Failure::input(&e.to_string()).with_next(guide::template_syntax(&scope.file)))
}

#[cfg(target_os = "macos")]
fn project() -> Result<String, Failure> {
    env::current_dir()
        .and_then(|path| path.canonicalize())
        .map_err(|_| Failure::input("project unavailable"))?
        .into_os_string()
        .into_string()
        .map_err(|_| Failure::input("project path must be UTF-8"))
}

fn check(offline: bool, scope: &Scope, out: &mut impl Write) -> Result<(), Failure> {
    let template = read_template(scope)?;
    let aliases: Vec<_> = template.aliases().into_iter().collect();
    let required = if aliases.is_empty() {
        "none".to_owned()
    } else {
        aliases.join(", ")
    };
    let reason = if offline {
        "offline".to_owned()
    } else {
        #[cfg(target_os = "macos")]
        {
            let facts = status::probe(scope, &aliases)?;
            if facts.answered {
                writeln!(out, "syntax: valid").map_err(|_| Failure::transport())?;
                for (alias, state) in &facts.aliases {
                    writeln!(out, "{alias}: {state}").map_err(|_| Failure::transport())?;
                }
                if let Some(missing) = facts.failure {
                    return Err(missing);
                }
                writeln!(out, "required: {required}").map_err(|_| Failure::transport())?;
                return Ok(());
            }
            // Readiness could not be asked. The syntax result stands, so the status stays
            // 0, and stderr says how to make the desktop answer.
            let state = facts.failure.unwrap_or_else(|| Failure::remote(Code::Unavailable));
            if let Some(next) = &state.next {
                guide::note(next);
            }
            state.message
        }
        #[cfg(not(target_os = "macos"))]
        {
            "desktop unavailable".to_owned()
        }
    };
    writeln!(
        out,
        "syntax: valid\nbindings: unchecked ({reason})\nrequired: {required}"
    )
    .map_err(|_| Failure::transport())
}
