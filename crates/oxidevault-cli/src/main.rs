//! Public terminal interface for project templates and attended local vault access.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-1] [FR-2] [FR-4] [FR-5]

#[cfg(target_os = "macos")]
mod client;
#[cfg(target_os = "macos")]
mod run;

use std::env;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Write};
use std::process::ExitCode;

use oxidevault_access::protocol::Code;
use oxidevault_access::template::Template;

const USAGE: &str = "Usage: oxidevault-cli check [--offline] | pair | run -- <command> [args...] | agent workflow-status --binding <alias> --ref <40-hex-sha>";

struct Failure {
    status: u8,
    message: String,
    #[cfg(target_os = "macos")]
    remote: Option<Code>,
}

impl Failure {
    fn local(status: u8, message: &str) -> Self {
        Self {
            status,
            message: message.into(),
            #[cfg(target_os = "macos")]
            remote: None,
        }
    }
    fn input(message: &str) -> Self {
        Self::local(2, message)
    }
    fn transport() -> Self {
        Self::local(5, "local protocol or transport error")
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
            #[cfg(target_os = "macos")]
            remote: Some(code),
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match dispatch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let _ = writeln!(io::stderr().lock(), "oxidevault-cli: {}", err.message);
            ExitCode::from(err.status)
        }
    }
}

fn dispatch(args: &[OsString]) -> Result<(), Failure> {
    let output = &mut io::stdout().lock();
    match args {
        [flag] if flag == "--help" || flag == "-h" => writeln!(output, "{USAGE}").map_err(|_| Failure::transport()),
        [flag] if flag == "--version" => {
            writeln!(output, "oxidevault-cli {}", env!("CARGO_PKG_VERSION")).map_err(|_| Failure::transport())
        }
        [command] if command == "check" => check(false, output),
        [command, flag] if command == "check" && flag == "--offline" => check(true, output),
        #[cfg(target_os = "macos")]
        [command] if command == "pair" => client::pair(),
        #[cfg(target_os = "macos")]
        [command, separator, child @ ..] if command == "run" && separator == "--" && !child.is_empty() => {
            run::launch(child)
        }
        #[cfg(target_os = "macos")]
        [agent, operation, opt_binding, binding, opt_ref, revision]
            if agent == "agent"
                && operation == "workflow-status"
                && opt_binding == "--binding"
                && opt_ref == "--ref" =>
        {
            use oxidevault_access::protocol::{Operation, ResultBody};
            let binding = binding.to_str().ok_or_else(|| Failure::input("invalid binding"))?;
            let revision = revision.to_str().ok_or_else(|| Failure::input("invalid commit"))?;
            if binding.is_empty()
                || !binding.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
                || binding.as_bytes()[0].is_ascii_digit()
                || revision.len() != 40
                || !revision.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(Failure::input("expected a binding alias and 40-hex commit"));
            }
            let op = Operation::WorkflowStatus {
                project: project()?,
                binding: binding.into(),
                revision: revision.to_ascii_lowercase(),
            };
            let (
                _,
                ResultBody::Workflow {
                    status,
                    conclusion,
                    failed_job,
                },
            ) = client::Client::authenticated()?.request(op)?
            else {
                return Err(Failure::transport());
            };
            let mut result = serde_json::json!({"status":status,"conclusion":conclusion});
            if let Some(name) = failed_job {
                result["failed_job"] = name.into();
            }
            writeln!(output, "{result}").map_err(|_| Failure::transport())
        }
        #[cfg(not(target_os = "macos"))]
        [command, ..] if command == "pair" || command == "run" || command == "agent" => {
            Err(Failure::remote(Code::Unavailable))
        }
        _ => Err(Failure::input(USAGE)),
    }
}

fn read_template() -> Result<Template, Failure> {
    let file = File::open(".env.oxidevault")
        .map_err(|_| Failure::input("cannot open .env.oxidevault in the working directory"))?;
    Template::read(file).map_err(|e| Failure::input(&e.to_string()))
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

fn check(offline: bool, out: &mut impl Write) -> Result<(), Failure> {
    let template = read_template()?;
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
            use oxidevault_access::protocol::BindingState;
            match client::readiness(project()?) {
                Ok(bindings) => {
                    if bindings.keys().map(String::as_str).ne(aliases.iter().copied()) {
                        return Err(Failure::remote(Code::PlanChanged));
                    }
                    writeln!(out, "syntax: valid").map_err(|_| Failure::transport())?;
                    for (key, state) in &bindings {
                        let display = match state {
                            BindingState::Ready => "ready",
                            BindingState::Missing => "missing",
                        };
                        writeln!(out, "{key}: {display}").map_err(|_| Failure::transport())?;
                    }
                    if bindings.values().any(|s| *s == BindingState::Missing) {
                        return Err(Failure::remote(Code::MissingBinding));
                    }
                    writeln!(out, "required: {required}").map_err(|_| Failure::transport())?;
                    return Ok(());
                }
                Err(err) if err.remote == Some(Code::MissingBinding) => {
                    writeln!(out, "syntax: valid").map_err(|_| Failure::transport())?;
                    for alias in aliases {
                        writeln!(out, "{alias}: missing").map_err(|_| Failure::transport())?;
                    }
                    return Err(err);
                }
                Err(err)
                    if matches!(
                        err.remote,
                        Some(
                            Code::Unpaired
                                | Code::Unavailable
                                | Code::Locked
                                | Code::Disabled
                                | Code::Busy
                                | Code::Suspended
                        )
                    ) =>
                {
                    err.message
                }
                Err(err) => return Err(err),
            }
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
