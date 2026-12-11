//! A scripted stand-in for the desktop broker, for client tests. It answers one
//! connection from a fixed script and never prompts. Include it from another crate's
//! tests with `#[path = "../../oxidevault-access/tests/support/scripted_broker.rs"]`.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read, Write};

use oxidevault_access::protocol::{
    BindingState, Code, Incoming, Operation, Reply, ResultBody, Secret, read_incoming, write_reply,
    write_unsupported_version,
};

/// What the broker knows about one environment of the project. `None` is the default one.
pub(crate) struct Environment {
    pub(crate) bindings: BTreeMap<String, BindingState>,
    /// Synthetic values a `launch` releases. `Err` refuses the launch.
    pub(crate) release: Result<BTreeMap<String, String>, Code>,
}

pub(crate) struct Script {
    /// The only accepted pair credential, as 64 lowercase hex characters.
    pub(crate) bearer: String,
    /// The only known project folder.
    pub(crate) project: String,
    pub(crate) environments: BTreeMap<Option<String>, Environment>,
    /// The answer to `show_project`: `Ok` is `shown`.
    pub(crate) show: Result<(), Code>,
}

impl Script {
    fn environment(&self, project: &str, name: Option<&String>) -> Result<&Environment, Code> {
        // An unknown environment is never answered from the default one.
        self.environments
            .get(&name.cloned())
            .filter(|_| project == self.project)
            .ok_or(Code::MissingBinding)
    }

    fn answer(&self, authenticated: &mut bool, operation: &Operation) -> Result<ResultBody, Code> {
        if let Operation::Authenticate { bearer, .. } = operation {
            *authenticated = bearer.expose() == self.bearer;
            return if *authenticated {
                Ok(ResultBody::Authenticated)
            } else {
                Err(Code::Unpaired)
            };
        }
        if !*authenticated {
            return Err(Code::Unpaired);
        }
        match operation {
            Operation::CheckBindings { project, environment } => Ok(ResultBody::Bindings {
                bindings: self.environment(project, environment.as_ref())?.bindings.clone(),
            }),
            Operation::ShowProject { project, .. } if *project == self.project => self.show.map(|()| ResultBody::Shown),
            Operation::ShowProject { .. } => Err(Code::InvalidRequest),
            Operation::Launch {
                project, environment, ..
            } => {
                let values = self.environment(project, environment.as_ref())?.release.clone()?;
                Ok(ResultBody::Released {
                    env: values.into_iter().map(|(k, v)| (k, Secret::new(v))).collect(),
                })
            }
            Operation::LaunchAck { .. } | Operation::LaunchFailed { .. } => Ok(ResultBody::Authenticated),
            _ => Err(Code::WrongCapability),
        }
    }
}

/// Answer requests until the client closes the connection. Returns the operations seen,
/// as `Operation`'s redacted debug names with the environment where one was sent.
///
/// # Errors
/// Returns an error for a malformed frame or a failed write.
pub(crate) fn serve(stream: &mut (impl Read + Write), script: &Script) -> io::Result<Vec<String>> {
    let mut seen = Vec::new();
    let mut authenticated = false;
    loop {
        let request = match read_incoming(stream) {
            Ok(Incoming::Request(request)) => request,
            Ok(Incoming::UnsupportedVersion { id, version }) => {
                write_unsupported_version(stream, &id, version)?;
                seen.push(format!("unsupported version {version}"));
                return Ok(seen);
            }
            Err(err) if err.kind() == ErrorKind::UnexpectedEof => return Ok(seen),
            Err(err) => return Err(err),
        };
        let operation = request.operation();
        seen.push(match operation {
            Operation::CheckBindings {
                environment: Some(name),
                ..
            }
            | Operation::ShowProject {
                environment: Some(name),
                ..
            }
            | Operation::Launch {
                environment: Some(name),
                ..
            } => format!("{operation:?} {name}"),
            _ => format!("{operation:?}"),
        });
        let reply = match script.answer(&mut authenticated, operation) {
            Ok(body) => Reply::success(request.id(), body)?,
            Err(code) => Reply::failure(request.id(), code)?,
        };
        write_reply(stream, &reply)?;
    }
}
