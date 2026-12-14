//! Public terminal interface for project templates and attended local vault access.
//!
//! Results that a tool parses are written to stdout. Guidance, the waiting line and
//! failures are written to stderr. Exit statuses: 0 the command completed, 2 invalid
//! input or template, 3 unavailable bindings or session, 4 denied, declined, cancelled or
//! expired, 5 transport, launch or provider failure, 6 reserved for a `guard` or `scan`
//! finding (added in a later task), 7 this client is paused by a rate limit or a cool-down
//! and must wait.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-1] [FR-2] [FR-4] [FR-5] [FR-9] [FR-10] [FR-15] [FR-17] [DES-OUTPUT]
//! @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-4] [NFR-2] [DES-ERR] [DES-API]

#[cfg(target_os = "macos")]
mod client;
mod guide;
mod render;
#[cfg(target_os = "macos")]
mod run;
#[cfg(target_os = "macos")]
mod status;

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

use oxidevault_access::protocol::Code;
use oxidevault_access::status::{Access, AliasState, Desktop, Pair, StatusAlias, StatusDocument, StatusError, Vault};
use oxidevault_access::template::{self, Template, Value};

use guide::{Guidance, Topic};

struct Failure {
    status: u8,
    message: String,
    /// What the person does next. Printed on stderr after the message.
    next: Option<Guidance>,
    /// The state a `status --json` document reports for this failure.
    state: Option<StatusError>,
    #[cfg(target_os = "macos")]
    remote: Option<Code>,
    /// The seconds a `declined`, `client_limited` or `cooling_down` refusal says to wait.
    #[cfg(target_os = "macos")]
    retry_after_s: Option<u32>,
}

impl Failure {
    fn local(status: u8, message: &str) -> Self {
        Self {
            status,
            message: message.into(),
            next: None,
            state: None,
            #[cfg(target_os = "macos")]
            remote: None,
            #[cfg(target_os = "macos")]
            retry_after_s: None,
        }
    }
    fn input(message: &str) -> Self {
        Self::local(2, message)
    }
    fn usage(topic: Topic, message: &str) -> Self {
        Self::input(message).with_next(Guidance::new(format!(
            "run `oxidevault-cli {}--help` for usage.",
            topic.command()
        )))
    }
    fn transport() -> Self {
        Self::local(5, "local protocol or transport error").with_state(StatusError::TransportError)
    }
    fn with_next(mut self, next: Guidance) -> Self {
        self.next = Some(next);
        self
    }
    fn with_state(mut self, state: StatusError) -> Self {
        self.state = Some(state);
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
            // The two waits carry the seconds. `Failure::refusal` words them with the wait.
            Code::ClientLimited => (7, "too many requests from this client"),
            Code::CoolingDown => (7, "client paused after repeated denials"),
            Code::Unavailable => (3, "OxideVault is not accepting requests"),
            Code::ResultTooLarge => (5, "result exceeds the local message limit"),
            Code::MissingBinding => (3, "missing binding"),
            Code::Denied => (4, "denied"),
            Code::Declined => (4, "declined on the desktop"),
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
            // A plan that differs from the template means the desktop reads it differently.
            state: Some(if code == Code::PlanChanged {
                StatusError::InvalidTemplate
            } else {
                StatusError::from(code)
            }),
            #[cfg(target_os = "macos")]
            remote: Some(code),
            #[cfg(target_os = "macos")]
            retry_after_s: None,
        }
    }

    /// The failure for a refusal as the reply carried it: the wait of `declined`,
    /// `client_limited` and `cooling_down`, and the desktop's version of a version refusal.
    /// No message holds anything but a number of seconds or a version.
    ///
    /// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-4] [NFR-2] [DES-ERR]
    #[cfg(target_os = "macos")]
    fn refusal(code: Code, retry_after_s: Option<u32>, supported: Option<u32>) -> Self {
        let mut failure = Self::remote(code);
        match (code, retry_after_s, supported) {
            (Code::Declined | Code::ClientLimited | Code::CoolingDown, Some(seconds), _) => {
                failure.message = guide::wait_message(code, seconds);
                failure.next = Some(guide::wait_next(code));
                failure.retry_after_s = Some(seconds);
            }
            (Code::UnsupportedVersion, _, desktop) => {
                failure.message = guide::version_message(desktop);
                failure.next = Some(guide::same_release());
            }
            _ => {}
        }
        failure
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
    Status { json: bool, all: bool, scope: Scope },
    Projects { json: bool },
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
                let _ = write!(stderr, "{}", next.lines());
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
    let invalid = || Failure::input("invalid environment name").with_next(guide::environment_rule());
    let environment = match environment {
        None => None,
        Some(name) => Some(name.to_str().ok_or_else(invalid)?.to_owned()),
    };
    let file = template::file_name(environment.as_deref()).ok_or_else(invalid)?;
    Ok(Scope { environment, file })
}

/// The options a command took.
struct Flags {
    offline: bool,
    json: bool,
    all: bool,
    scope: Scope,
}

/// Read the options a command has, in any order. An option the command does not have is an
/// error, and so is a repeated one. `--all` reads every environment, so `--env` cannot join it.
fn options(topic: Topic, args: &[OsString], allowed: &[&str]) -> Result<Flags, Failure> {
    let (mut offline, mut json, mut all, mut environment) = (false, false, false, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let name = arg.to_str().filter(|name| allowed.contains(name));
        match name {
            Some("--offline") if !offline => offline = true,
            Some("--json") if !json => json = true,
            Some("--all") if !all => all = true,
            Some("--env") if environment.is_none() => {
                environment = Some(
                    rest.next()
                        .ok_or_else(|| Failure::usage(topic, "--env requires a name"))?,
                );
            }
            _ => return Err(Failure::usage(topic, "unknown or repeated option")),
        }
    }
    if all && environment.is_some() {
        return Err(Failure::usage(
            topic,
            "--all reads every environment and takes no --env",
        ));
    }
    Ok(Flags {
        offline,
        json,
        all,
        scope: scope(environment)?,
    })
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
        Some("projects") => Topic::Projects,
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
            let flags = options(topic, own, &["--env"])?;
            Ok(Command::Run {
                scope: flags.scope,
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
            let flags = options(topic, rest, &["--offline", "--env"])?;
            Ok(Command::Check {
                offline: flags.offline,
                scope: flags.scope,
            })
        }
        Topic::Status => {
            let flags = options(topic, rest, &["--json", "--all", "--env"])?;
            Ok(Command::Status {
                json: flags.json,
                all: flags.all,
                scope: flags.scope,
            })
        }
        Topic::Projects => {
            let flags = options(topic, rest, &["--json"])?;
            Ok(Command::Projects { json: flags.json })
        }
        Topic::Setup => {
            let flags = options(topic, rest, &["--env"])?;
            Ok(Command::Setup { scope: flags.scope })
        }
        _ if rest.is_empty() => Ok(Command::Pair),
        _ => Err(Failure::usage(topic, "pair takes no option")),
    }
}

fn dispatch(command: Command) -> Result<(), Failure> {
    // The client label is checked before any file or socket is opened, by any command
    // that would talk to the desktop.
    #[cfg(target_os = "macos")]
    if !matches!(
        command,
        Command::Help(_) | Command::Version | Command::Check { offline: true, .. }
    ) && let Err(failure) = client::select_label()
    {
        // `--json` still prints its one document, so a parser never reads an empty stdout.
        return match &command {
            Command::Status { json: true, all, scope } => {
                status::refused((!all).then_some(scope), failure, &mut io::stdout().lock())
            }
            _ => Err(failure),
        };
    }
    let output = &mut io::stdout().lock();
    match command {
        Command::Help(topic) => write!(output, "{}", guide::help(topic)).map_err(|_| Failure::transport()),
        Command::Version => {
            writeln!(output, "oxidevault-cli {}", env!("CARGO_PKG_VERSION")).map_err(|_| Failure::transport())
        }
        Command::Check { offline, scope } => check(offline, &scope, output),
        #[cfg(target_os = "macos")]
        Command::Status { json, all, scope } => status::status(json, all, &scope, output),
        #[cfg(target_os = "macos")]
        Command::Projects { json } => status::projects(json, output),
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
            let (
                _,
                ResultBody::Workflow {
                    status,
                    conclusion,
                    failed_job,
                },
            ) = client.request_asking(op, guide::WAITING_AFTER, guide::WAITING)?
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
        | Command::Projects { .. }
        | Command::Setup { .. }
        | Command::Pair
        | Command::Run { .. }
        | Command::WorkflowStatus { .. } => Err(Failure::remote(Code::Unavailable)),
    }
}

fn read_template(scope: &Scope) -> Result<Template, Failure> {
    let file = template::open_file(scope.file.as_ref()).map_err(|err| {
        if err.kind() == io::ErrorKind::InvalidInput {
            return Failure::input(&format!("{} must be a regular project file", scope.file))
                .with_next(guide::template_irregular(&scope.file))
                .with_state(StatusError::InvalidTemplate);
        }
        Failure::input(&format!("cannot open {} in the working directory", scope.file))
            .with_next(guide::template_absent(&scope.file))
            .with_state(StatusError::NoTemplate)
    })?;
    Template::read(file).map_err(|e| {
        Failure::input(&e.to_string())
            .with_next(guide::template_syntax(&scope.file))
            .with_state(StatusError::InvalidTemplate)
    })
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

/// One declaration of a template: the alias it names and the key it sets, in key order.
#[derive(Clone)]
struct Declaration {
    alias: String,
    key: String,
}

fn declarations(template: &Template) -> Vec<Declaration> {
    template
        .entries()
        .iter()
        .filter_map(|(key, value)| match value {
            Value::Alias(alias) => Some(Declaration {
                alias: alias.clone(),
                key: key.clone(),
            }),
            Value::Literal(_) => None,
        })
        .collect()
}

/// Every declaration as a row nobody has asked about yet.
fn unchecked(declarations: &[Declaration]) -> Vec<StatusAlias> {
    declarations
        .iter()
        .map(|declaration| StatusAlias {
            name: declaration.alias.clone(),
            key: declaration.key.clone(),
            state: AliasState::Unchecked,
        })
        .collect()
}

fn check(offline: bool, scope: &Scope, out: &mut impl Write) -> Result<(), Failure> {
    let template = read_template(scope)?;
    let declarations = declarations(&template);
    let style = render::Style::detect();
    let write = |out: &mut dyn Write, doc: &StatusDocument, reason: Option<&str>| {
        out.write_all(render::check_text(doc, scope.environment.as_deref(), reason, style.color).as_bytes())
            .and_then(|()| out.flush())
            .map_err(|_| Failure::transport())
    };
    let document = |aliases: Vec<StatusAlias>| StatusDocument {
        desktop: Desktop::Unreachable,
        access: Access::Unknown,
        vault: Vault::Unknown,
        pair: Pair::Unknown,
        project: String::new(),
        environment: scope.environment.clone(),
        aliases,
        environments: None,
        ready: false,
        error: None,
        next_step: None,
    };
    let reason = if offline {
        "offline".to_owned()
    } else {
        #[cfg(target_os = "macos")]
        {
            let mut facts = status::probe(scope, &declarations);
            if facts.fault {
                return Err(facts.failure.take().unwrap_or_else(Failure::transport));
            }
            if facts.answered {
                write(out, &document(facts.aliases.clone()), None)?;
                return facts.failure.map_or(Ok(()), Err);
            }
            // Readiness could not be asked. The syntax result stands, so the status stays
            // 0, and stderr says how to make the desktop answer.
            let state = facts.failure.unwrap_or_else(|| Failure::remote(Code::Unavailable));
            if let Some(next) = &state.next {
                guide::show(next);
            }
            state.message
        }
        #[cfg(not(target_os = "macos"))]
        {
            "OxideVault is not accepting requests".to_owned()
        }
    };
    write(out, &document(unchecked(&declarations)), Some(&reason))
}
