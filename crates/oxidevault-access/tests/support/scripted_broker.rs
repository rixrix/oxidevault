//! A scripted stand-in for the desktop broker, for client tests. It answers one
//! connection from a fixed script and never prompts. Include it from another crate's
//! tests with `#[path = "../../oxidevault-access/tests/support/scripted_broker.rs"]`.
// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]

use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read, Write};

use oxidevault_access::protocol::{
    BindingState, Code, Incoming, ListedEnvironment, Operation, PairingUse, ProjectState, Release, Reply, ResultBody,
    Role, Secret, VERSION, VaultState, read_incoming, write_reply, write_unsupported_version,
};

/// The build identifier the scripted desktop reports when a client authenticates: a development
/// build of the workspace's version. It cannot be compared with a client of any build, so a
/// script gives the same answer whether or not the test run has an identifier.
pub(crate) const SYNTHETIC_BUILD: &str = concat!(env!("CARGO_PKG_VERSION"), "+dev");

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
    /// Why a `launch` releases: `Release::Approved`, or the facts of a grant that covers
    /// every launch of this script.
    pub(crate) release: Release,
    /// Whose pairing this is, as the desktop holds it.
    pub(crate) pairing_use: PairingUse,
    /// The answer to `list_projects`. `Ok` rows are sorted and cut to the protocol's bounds.
    pub(crate) projects: Result<Vec<ListedEnvironment>, Code>,
}

impl Script {
    fn environment(&self, project: &str, name: Option<&String>) -> Result<&Environment, Code> {
        // An unknown environment is never answered from the default one.
        self.environments
            .get(&name.cloned())
            .filter(|_| project == self.project)
            .ok_or(Code::MissingBinding)
    }

    fn answer(&self, authenticated: &mut Option<Role>, operation: &Operation) -> Result<ResultBody, Code> {
        if let Operation::Authenticate { role, bearer, .. } = operation {
            *authenticated = (bearer.expose() == self.bearer).then_some(*role);
            // Version 4 answers with the desktop's build. The empty acknowledgement now
            // answers only `launch_ack`, `launch_failed` and `fill_ack`.
            return if authenticated.is_some() {
                Ok(ResultBody::Session {
                    build: SYNTHETIC_BUILD.into(),
                })
            } else {
                Err(Code::Unpaired)
            };
        }
        if let Operation::DoctorProbe { project, environment } = operation {
            let known = project
                .as_ref()
                .is_some_and(|project| self.environment(project, environment.as_ref()).is_ok());
            let paired = authenticated.is_some();
            return Ok(ResultBody::Probe {
                pairing_use: (paired && self.pairing_use == PairingUse::Agent).then_some(PairingUse::Agent),
                protocol: VERSION,
                build: SYNTHETIC_BUILD.into(),
                paired,
                vault: paired.then_some(VaultState::Unlocked),
                project: (paired && known).then_some(ProjectState::Active),
            });
        }
        let Some(role) = *authenticated else {
            return Err(Code::Unpaired);
        };
        if operation.required_role() != Some(role) {
            return Err(Code::WrongCapability);
        }
        match operation {
            Operation::ClientOverview {} => Ok(ResultBody::overview(
                VaultState::Unlocked,
                None,
                None,
                Vec::new(),
                Vec::new(),
                Vec::new(),
            )),
            Operation::ListProjects {} => self.projects.clone().map(ResultBody::projects),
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
                    pairing_use: self.pairing_use,
                    env: values.into_iter().map(|(k, v)| (k, Secret::new(v))).collect(),
                    release: self.release,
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
    let mut authenticated = None;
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
        let answer = script.answer(&mut authenticated, operation);
        // A person answers a request in the desktop, which takes a moment. A grant covers the
        // request at once, and a refusal needs no person.
        if matches!(operation, Operation::Launch { .. })
            && matches!(
                answer,
                Ok(ResultBody::Released {
                    release: Release::Approved,
                    ..
                })
            )
        {
            std::thread::sleep(std::time::Duration::from_millis(900));
        }
        let reply = match answer {
            Ok(body) => Reply::success(request.id(), body)?,
            Err(code) => Reply::failure(request.id(), code)?,
        };
        write_reply(stream, &reply)?;
    }
}
