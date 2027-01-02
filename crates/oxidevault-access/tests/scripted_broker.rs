//! The scripted broker in `support/` answers the version 3 requests, so client tests
//! in other crates can rely on it.
// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
// @see docs/specs/310-project-bindings/spec.md [FR-2]
// @see docs/specs/310-project-bindings/design.md [DES-ADD]

#![cfg(unix)]

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::os::unix::net::UnixStream;
use std::thread;

use oxidevault_access::protocol::{
    Bearer, BindingState, Code, ListedAlias, ListedEnvironment, MAX_LISTED_ENVIRONMENTS, Operation, Outcome,
    ProjectState, Release, Request, ResultBody, Role, read_reply, write_request,
};

#[path = "support/scripted_broker.rs"]
mod scripted_broker;

use scripted_broker::{Environment, SYNTHETIC_BUILD, Script, serve};

const PROJECT: &str = "/synthetic/project";
const DEFAULT_MARKER: &str = "SYNTHETIC_DEFAULT_FIELD";
const STAGING_MARKER: &str = "SYNTHETIC_STAGING_FIELD";

fn script() -> Script {
    Script {
        pairing_use: oxidevault_access::protocol::PairingUse::Person,
        bearer: "5b".repeat(32),
        project: PROJECT.into(),
        environments: BTreeMap::from([
            (
                None,
                Environment {
                    bindings: BTreeMap::from([("api".into(), BindingState::Ready)]),
                    release: Ok(BTreeMap::from([("SAMPLE".into(), DEFAULT_MARKER.into())])),
                },
            ),
            (
                Some("staging".into()),
                Environment {
                    bindings: BTreeMap::from([("api".into(), BindingState::Missing)]),
                    release: Ok(BTreeMap::from([("SAMPLE".into(), STAGING_MARKER.into())])),
                },
            ),
            (
                Some("blocked".into()),
                Environment {
                    bindings: BTreeMap::new(),
                    release: Err(Code::Denied),
                },
            ),
        ]),
        show: Ok(()),
        release: Release::Approved,
        projects: Ok(vec![row("/synthetic/second", None), row(PROJECT, Some("staging"))]),
    }
}

fn row(project: &str, environment: Option<&str>) -> ListedEnvironment {
    ListedEnvironment {
        project: project.into(),
        environment: environment.map(str::to_owned),
        state: ProjectState::Active,
        aliases: vec![
            ListedAlias {
                name: "api".into(),
                key: "SAMPLE".into(),
                state: BindingState::Ready,
            },
            ListedAlias {
                name: "api".into(),
                key: "OTHER".into(),
                state: BindingState::Ready,
            },
        ],
    }
}

fn authenticate(client: &mut Client, role: Role) -> io::Result<()> {
    assert!(matches!(
        client.ask(Operation::Authenticate {
            role,
            bearer: Bearer::new("5b".repeat(32))?,
            build: "synthetic-build".into(),
        })?,
        Outcome::Success(ResultBody::Session { build }) if build == SYNTHETIC_BUILD
    ));
    Ok(())
}

struct Client {
    stream: UnixStream,
    next: u32,
}

impl Client {
    fn ask(&mut self, operation: Operation) -> io::Result<Outcome> {
        self.next += 1;
        let id = format!("r{}", self.next);
        write_request(&mut self.stream, &Request::new(&id, operation)?)?;
        let reply = read_reply(&mut self.stream)?;
        assert_eq!(reply.id(), id);
        Ok(reply.into_outcome())
    }
}

fn session(script: Script, client: impl FnOnce(&mut Client) -> io::Result<()>) -> io::Result<Vec<String>> {
    let (near, mut far) = UnixStream::pair()?;
    let broker = thread::spawn(move || serve(&mut far, &script));
    let mut near = Client { stream: near, next: 0 };
    client(&mut near)?;
    drop(near);
    broker.join().map_err(|_| io::Error::other("broker thread"))?
}

fn environment(name: &str) -> Option<String> {
    Some(name.to_owned())
}

#[test]
fn answers_project_and_environment_requests() -> io::Result<()> {
    let seen = session(script(), |client| {
        assert!(matches!(
            client.ask(Operation::ShowProject {
                project: PROJECT.into(),
                environment: None
            })?,
            Outcome::Failure(Code::Unpaired)
        ));
        assert!(matches!(
            client.ask(Operation::Authenticate {
                role: Role::Terminal,
                bearer: Bearer::new("5b".repeat(32))?,
                build: "synthetic-build".into(),
            })?,
            Outcome::Success(ResultBody::Session { build }) if build == SYNTHETIC_BUILD
        ));
        for name in [None, environment("staging")] {
            assert!(matches!(
                client.ask(Operation::ShowProject {
                    project: PROJECT.into(),
                    environment: name
                })?,
                Outcome::Success(ResultBody::Shown)
            ));
        }
        for (name, state) in [
            (None, BindingState::Ready),
            (environment("staging"), BindingState::Missing),
        ] {
            let Outcome::Success(ResultBody::Bindings { bindings }) = client.ask(Operation::CheckBindings {
                project: PROJECT.into(),
                environment: name,
            })?
            else {
                panic!("expected bindings");
            };
            assert_eq!(bindings, BTreeMap::from([("api".to_owned(), state)]));
        }
        // An environment the broker does not know is not answered from the default one.
        assert!(matches!(
            client.ask(Operation::CheckBindings {
                project: PROJECT.into(),
                environment: environment("unknown")
            })?,
            Outcome::Failure(Code::MissingBinding)
        ));
        for (name, marker) in [(None, DEFAULT_MARKER), (environment("staging"), STAGING_MARKER)] {
            let Outcome::Success(ResultBody::Released {
                pairing_use: oxidevault_access::protocol::PairingUse::Person,
                env,
                release: Release::Approved,
            }) = client.ask(Operation::Launch {
                masking: oxidevault_access::protocol::Masking::Off,
                project: PROJECT.into(),
                environment: name,
                executable: "/synthetic/bin/tool".into(),
                argv: vec![],
            })?
            else {
                panic!("expected a release");
            };
            assert_eq!(env["SAMPLE"].expose(), marker);
        }
        assert!(matches!(
            client.ask(Operation::Launch {
                masking: oxidevault_access::protocol::Masking::Off,
                project: PROJECT.into(),
                environment: environment("blocked"),
                executable: "/synthetic/bin/tool".into(),
                argv: vec![],
            })?,
            Outcome::Failure(Code::Denied)
        ));
        assert!(matches!(
            client.ask(Operation::RedeemFill { ticket: "t1".into() })?,
            Outcome::Failure(Code::WrongCapability)
        ));
        Ok(())
    })?;
    assert_eq!(
        seen,
        [
            "ShowProject",
            "Authenticate",
            "ShowProject",
            "ShowProject staging",
            "CheckBindings",
            "CheckBindings staging",
            "CheckBindings unknown",
            "Launch",
            "Launch staging",
            "Launch blocked",
            "RedeemFill",
        ]
    );
    Ok(())
}

#[test]
fn reports_busy_and_refuses_an_older_client() -> io::Result<()> {
    let busy = Script {
        show: Err(Code::Busy),
        ..script()
    };
    session(busy, |client| {
        client.ask(Operation::Authenticate {
            role: Role::Terminal,
            bearer: Bearer::new("5b".repeat(32))?,
            build: "synthetic-build".into(),
        })?;
        assert!(matches!(
            client.ask(Operation::ShowProject {
                project: PROJECT.into(),
                environment: None
            })?,
            Outcome::Failure(Code::Busy)
        ));
        Ok(())
    })?;
    let seen = session(script(), |client| {
        let payload = br#"{"v":2,"id":"old-1","op":"check_bindings","project":"/synthetic/project"}"#;
        client.stream.write_all(&(payload.len() as u32).to_le_bytes())?;
        client.stream.write_all(payload)?;
        let mut reply = Vec::new();
        io::Read::read_to_end(&mut client.stream, &mut reply)?;
        assert_eq!(
            &reply[4..],
            br#"{"v":2,"id":"old-1","ok":false,"code":"unsupported_version"}"#
        );
        Ok(())
    })?;
    assert_eq!(seen, ["unsupported version 2"]);
    Ok(())
}

#[test]
fn reports_a_grant_without_naming_it() -> io::Result<()> {
    let granted = Release::Granted {
        expires_at: 1_800_000_000,
        used: 8,
        use_limit: 100,
    };
    let covered = Script {
        release: granted,
        ..script()
    };
    session(covered, |client| {
        authenticate(client, Role::Terminal)?;
        let Outcome::Success(ResultBody::Released { env, release, .. }) = client.ask(Operation::Launch {
            masking: oxidevault_access::protocol::Masking::Off,
            project: PROJECT.into(),
            environment: None,
            executable: "/synthetic/bin/tool".into(),
            argv: vec![],
        })?
        else {
            panic!("expected a release");
        };
        assert_eq!(release, granted);
        assert_eq!(env["SAMPLE"].expose(), DEFAULT_MARKER);
        Ok(())
    })?;
    Ok(())
}

#[test]
fn lists_projects_for_a_terminal_pair_only() -> io::Result<()> {
    let seen = session(script(), |client| {
        assert!(matches!(
            client.ask(Operation::ListProjects {})?,
            Outcome::Failure(Code::Unpaired)
        ));
        authenticate(client, Role::Terminal)?;
        let Outcome::Success(ResultBody::Projects { projects, truncated }) = client.ask(Operation::ListProjects {})?
        else {
            panic!("expected projects");
        };
        assert!(!truncated);
        // Sorted by folder then environment, and by key inside a row.
        let order: Vec<_> = projects
            .iter()
            .map(|row| (row.project.as_str(), row.environment.as_deref()))
            .collect();
        assert_eq!(order, [(PROJECT, Some("staging")), ("/synthetic/second", None)]);
        let keys: Vec<_> = projects[0].aliases.iter().map(|alias| alias.key.as_str()).collect();
        assert_eq!(keys, ["OTHER", "SAMPLE"]);
        Ok(())
    })?;
    assert_eq!(seen, ["ListProjects", "Authenticate", "ListProjects"]);

    session(script(), |client| {
        authenticate(client, Role::Browser)?;
        for operation in [
            Operation::ListProjects {},
            Operation::CheckBindings {
                project: PROJECT.into(),
                environment: None,
            },
        ] {
            assert!(matches!(
                client.ask(operation)?,
                Outcome::Failure(Code::WrongCapability)
            ));
        }
        Ok(())
    })?;

    let many = Script {
        projects: Ok((0..=MAX_LISTED_ENVIRONMENTS)
            .map(|n| row(&format!("/synthetic/p{n:03}"), None))
            .collect()),
        ..script()
    };
    session(many, |client| {
        authenticate(client, Role::Terminal)?;
        let Outcome::Success(ResultBody::Projects { projects, truncated }) = client.ask(Operation::ListProjects {})?
        else {
            panic!("expected projects");
        };
        assert_eq!(projects.len(), MAX_LISTED_ENVIRONMENTS);
        assert!(truncated);
        Ok(())
    })?;

    let refused = Script {
        projects: Err(Code::Locked),
        ..script()
    };
    session(refused, |client| {
        authenticate(client, Role::Terminal)?;
        assert!(matches!(
            client.ask(Operation::ListProjects {})?,
            Outcome::Failure(Code::Locked)
        ));
        Ok(())
    })?;
    Ok(())
}
