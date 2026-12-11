//! The scripted broker in `support/` answers the version 2 requests, so client tests
//! in other crates can rely on it.

#![cfg(unix)]

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::os::unix::net::UnixStream;
use std::thread;

use oxidevault_access::protocol::{
    Bearer, BindingState, Code, Operation, Outcome, Request, ResultBody, Role, read_reply, write_request,
};

#[path = "support/scripted_broker.rs"]
mod scripted_broker;

use scripted_broker::{Environment, Script, serve};

const PROJECT: &str = "/synthetic/project";
const DEFAULT_MARKER: &str = "SYNTHETIC_DEFAULT_FIELD";
const STAGING_MARKER: &str = "SYNTHETIC_STAGING_FIELD";

fn script() -> Script {
    Script {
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
    }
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
                bearer: Bearer::new("5b".repeat(32))?
            })?,
            Outcome::Success(ResultBody::Authenticated)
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
            let Outcome::Success(ResultBody::Released { env }) = client.ask(Operation::Launch {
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
        let payload = br#"{"v":1,"id":"old-1","op":"check_bindings","project":"/synthetic/project"}"#;
        client.stream.write_all(&(payload.len() as u32).to_le_bytes())?;
        client.stream.write_all(payload)?;
        let mut reply = Vec::new();
        io::Read::read_to_end(&mut client.stream, &mut reply)?;
        assert_eq!(
            &reply[4..],
            br#"{"v":1,"id":"old-1","ok":false,"code":"unsupported_version"}"#
        );
        Ok(())
    })?;
    assert_eq!(seen, ["unsupported version 1"]);
    Ok(())
}
