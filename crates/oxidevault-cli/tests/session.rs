//! Subprocess checks of the answer to `authenticate`: a `Session` admits the client, and an
//! answer of any other kind is refused as a transport error. Every value is synthetic.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-PAIR]

#![cfg(target_os = "macos")]

#[path = "fixtures/harness.rs"]
#[allow(dead_code, reason = "each test binary uses a part of the shared harness")]
mod harness;

use std::io;

use oxidevault_access::protocol::{Reply, ResultBody, read_request, write_reply};

use harness::{Setup, session};

fn answered_with(setup: &Setup, body: fn() -> ResultBody) -> io::Result<harness::Done> {
    setup.drive(&mut setup.cli(&["projects"]), b"", |stream| {
        let request = read_request(stream)?;
        write_reply(stream, &Reply::success(request.id(), body())?)
    })
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-PAIR]
#[test]
fn a_session_admits_the_client_and_any_other_answer_is_refused() -> io::Result<()> {
    let setup = Setup::new()?;
    // A session lets the client go on: the next request is the project list.
    let mut later = Vec::new();
    let admitted = setup.drive(&mut setup.cli(&["projects"]), b"", |stream| {
        let request = read_request(stream)?;
        write_reply(stream, &Reply::success(request.id(), session())?)?;
        later.push(format!("{:?}", read_request(stream)?.operation()));
        Ok(())
    })?;
    assert_eq!(later, ["ListProjects"], "{}", admitted.stderr);

    for body in [(|| ResultBody::Authenticated) as fn() -> ResultBody, || {
        ResultBody::Shown
    }] {
        let done = answered_with(&setup, body)?;
        assert_eq!(done.code, Some(5), "{}", done.stderr);
        assert!(done.stdout.is_empty());
        assert_eq!(done.stderr, "oxidevault-cli: local protocol or transport error\n");
    }
    Ok(())
}
