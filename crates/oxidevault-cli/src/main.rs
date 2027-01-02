// OxideVault · rixrix/oxidevault · OVLT-4F564C54
//! Public terminal interface for project templates and attended local vault access.
//!
//! Results that a tool parses are written to stdout. Guidance, the waiting line and
//! failures are written to stderr. Exit statuses: 0 the command completed, 2 invalid
//! input or template, 3 unavailable bindings or session, 4 denied, declined, cancelled or
//! expired, 5 transport, launch or provider failure, 6 a scan finding
//! or input that could not be checked, 7 this client is paused by a rate limit or a cool-down
//! and must wait.
//!
//! Hook input has its own convention. Any refusal exits 2 with one fixed warning.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-1] [FR-2] [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-OVR] [DES-READ]
// @see docs/specs/410-agent-tools/spec.md [FR-6] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-LOOKUP]

mod agent;
mod args;
#[cfg(target_os = "macos")]
mod client;
mod command_check;
#[cfg(target_os = "macos")]
mod describe;
#[cfg(target_os = "macos")]
mod diagnose;
#[cfg(target_os = "macos")]
mod git;
#[cfg(target_os = "macos")]
mod git_config;
mod guide;
mod hook;
#[cfg(target_os = "macos")]
mod interpreter;
#[cfg(target_os = "macos")]
mod mask;
mod render;
#[cfg(target_os = "macos")]
mod run;
mod scan;
#[cfg(target_os = "macos")]
mod spawn;
#[cfg(target_os = "macos")]
mod status;
mod watch;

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
            Code::CoolingDown => (7, "client paused after denials or no answer"),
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

    // @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
    // @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
    /// The failure for a refusal as the reply carried it: the wait of `declined`,
    /// `client_limited` and `cooling_down`, and the desktop's version of a version refusal.
    /// No message holds anything but a number of seconds or a version.
    ///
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

/// What the person asked for about masking on the command line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Asked {
    Default,
    Mask,
    NoMask,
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
    Watch,
    Completions(clap_complete::Shell),
    Check {
        offline: bool,
        scope: Scope,
    },
    Status {
        json: bool,
        all: bool,
        scope: Scope,
    },
    Diagnose {
        json: bool,
        skill_build: Option<String>,
        program: Option<OsString>,
    },
    Describe {
        json: bool,
        scope: Scope,
    },
    Projects {
        json: bool,
    },
    Setup {
        scope: Scope,
    },
    Pair {
        /// Ask for a pairing that an agent uses. The person decides on the desktop.
        agent: bool,
    },
    Run {
        scope: Scope,
        masking: Asked,
        child: Vec<OsString>,
    },
    ScanExact {
        scope: Scope,
        json: bool,
    },
    ScanFiles {
        home: bool,
        json: bool,
    },
    Scan {
        json: bool,
    },
    GitHelper {
        get: bool,
    },
    GitConfig {
        host: String,
        setup: bool,
    },
    AgentShow(agent::Text),
    WorkflowStatus {
        binding: String,
        revision: String,
    },
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if let Some(status) = hook::dispatch(&args) {
        return status;
    }
    match args::parse(&args).and_then(dispatch) {
        Ok(code) => code,
        Err(err) => {
            let mut stderr = io::stderr().lock();
            let _ = writeln!(
                stderr,
                "{}",
                guide::fit_error(&format!("oxidevault-cli: {}", err.message))
            );
            if let Some(next) = &err.next {
                let _ = write!(stderr, "{}", next.lines());
            }
            ExitCode::from(err.status)
        }
    }
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-OVR]
// @see docs/specs/410-agent-tools/spec.md [FR-6] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-LOOKUP]
fn dispatch(command: Command) -> Result<ExitCode, Failure> {
    // The client label is checked before any file or socket is opened, by any command
    // that would talk to the desktop.
    #[cfg(target_os = "macos")]
    if !matches!(
        command,
        Command::Help(_)
            | Command::Version
            | Command::Watch
            | Command::Completions(_)
            | Command::Scan { .. }
            | Command::ScanFiles { .. }
            | Command::AgentShow(_)
            | Command::GitHelper { .. }
            | Command::GitConfig { .. }
            | Command::Check { offline: true, .. }
    ) && let Err(failure) = client::select_label()
    {
        // `--json` still prints its one document, so a parser never reads an empty stdout.
        return match &command {
            Command::Status { json: true, all, scope } => {
                status::refused((!all).then_some(scope), failure, &mut io::stdout().lock())
            }
            Command::Describe { json: true, scope } => {
                describe::refused(true, scope, failure, &mut io::stdout().lock())
            }
            Command::Diagnose { json: true, .. } => diagnose::refused(failure, &mut io::stdout().lock()),
            _ => Err(failure),
        }
        .map(|()| ExitCode::SUCCESS);
    }
    let output = &mut io::stdout().lock();
    match command {
        #[cfg(target_os = "macos")]
        Command::ScanExact { scope, json } => scan::exact(scope.environment, json, output),
        Command::ScanFiles { home, json } => {
            return scan::run(home, json, output)
                .map(ExitCode::from)
                .map_err(|_| Failure::transport());
        }
        Command::Scan { json } => {
            let result = command_check::read();
            writeln!(output, "{}", render::command_check(result, json)).map_err(|_| Failure::transport())?;
            return Ok(if result == command_check::Outcome::Clean {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(6)
            });
        }
        #[cfg(target_os = "macos")]
        Command::GitHelper { get } => git::helper(get, output),
        #[cfg(target_os = "macos")]
        Command::GitConfig { host, setup } => git_config::report(&host, setup, output),
        Command::Watch => watch::launch(),
        Command::Completions(shell) => args::completions(shell, output),
        Command::AgentShow(text) => agent::show(text, output),
        Command::Help(topic) => {
            write!(output, "{}", render::fit(guide::help(topic).to_owned())).map_err(|_| Failure::transport())
        }
        Command::Version => {
            writeln!(output, "oxidevault-cli {}", env!("CARGO_PKG_VERSION")).map_err(|_| Failure::transport())
        }
        Command::Check { offline, scope } => check(offline, &scope, output),
        #[cfg(target_os = "macos")]
        Command::Status { json, all, scope } => status::status(json, all, &scope, output),
        #[cfg(target_os = "macos")]
        Command::Diagnose {
            json,
            skill_build,
            program,
        } => diagnose::diagnose(json, skill_build.as_deref(), program.as_ref(), output),
        #[cfg(target_os = "macos")]
        Command::Describe { json, scope } => describe::describe(json, &scope, output),
        #[cfg(target_os = "macos")]
        Command::Projects { json } => status::projects(json, output),
        #[cfg(target_os = "macos")]
        Command::Setup { scope } => status::setup(&scope, output),
        #[cfg(target_os = "macos")]
        Command::Pair { agent } => client::pair(agent, output),
        #[cfg(target_os = "macos")]
        Command::Run { scope, masking, child } => run::launch(&child, &scope, masking),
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
        Command::ScanExact { .. }
        | Command::GitHelper { .. }
        | Command::GitConfig { .. }
        | Command::Status { .. }
        | Command::Diagnose { .. }
        | Command::Describe { .. }
        | Command::Projects { .. }
        | Command::Setup { .. }
        | Command::Pair { .. }
        | Command::Run { .. }
        | Command::WorkflowStatus { .. } => Err(Failure::remote(Code::Unavailable)),
    }
    .map(|()| ExitCode::SUCCESS)
}

fn read_template(scope: &Scope) -> Result<Template, Failure> {
    parse_template(open_template(scope)?, scope)
}

fn open_template(scope: &Scope) -> Result<std::fs::File, Failure> {
    template::open_file(scope.file.as_ref()).map_err(|err| {
        if err.kind() == io::ErrorKind::InvalidInput {
            return Failure::input(&format!("{} must be a regular project file", scope.file))
                .with_next(guide::template_irregular(&scope.file))
                .with_state(StatusError::InvalidTemplate);
        }
        Failure::input(&format!("cannot open {} in the working directory", scope.file))
            .with_next(guide::template_absent(&scope.file))
            .with_state(StatusError::NoTemplate)
    })
}

fn parse_template(file: impl io::Read, scope: &Scope) -> Result<Template, Failure> {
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

// @see docs/specs/400-cli-and-terminal/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-OVR]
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
