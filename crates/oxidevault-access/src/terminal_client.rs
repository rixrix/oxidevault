//! Shared verified terminal connection. One request in flight per connection.
use crate::{
    credential,
    protocol::{Code, Operation, Outcome, Request, ResultBody, Role, read_reply, write_request},
    transport,
};
use std::{os::unix::net::UnixStream, path::Path, time::Duration};

#[derive(Debug)]
pub enum Failure {
    Unavailable,
    Unpaired,
    Transport,
    Invalid,
    Refused(Code, Option<u32>, Option<u32>),
}

/// Whether the answer to `authenticate` admits the client: the version 4 `Session`. The bare
/// acknowledgement is the version 3 answer, and a version 4 desktop never sends it. The
/// desktop's build is not read yet.
///
/// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [NFR-2] [DES-API]
fn admits_session(reply: &ResultBody) -> bool {
    matches!(reply, ResultBody::Session { .. })
}

pub struct Client {
    stream: UnixStream,
    next: u64,
}

impl Client {
    pub fn open(dir: &Path, timeout: Duration) -> Result<Self, Failure> {
        let stream = transport::connect(&dir.join("ipc")).map_err(|_| Failure::Unavailable)?;

        stream.set_read_timeout(Some(timeout)).map_err(|_| Failure::Transport)?;
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|_| Failure::Transport)?;
        Ok(Self { stream, next: 1 })
    }

    /// Present the stored pair credential on this connection.
    pub fn authenticate(&mut self, folder: &Path) -> Result<(), Failure> {
        let bearer = credential::load(folder).map_err(|_| Failure::Unpaired)?;
        let (_, reply) = self.request(Operation::Authenticate {
            role: Role::Terminal,
            bearer,
            // The package version stands in until the build identifier is derived.
            build: env!("CARGO_PKG_VERSION").into(),
        })?;
        if !admits_session(&reply) {
            return Err(Failure::Transport);
        }
        Ok(())
    }

    pub fn request(&mut self, op: Operation) -> Result<(String, ResultBody), Failure> {
        let id = format!("r{}", self.next);
        self.next = self.next.checked_add(1).ok_or(Failure::Transport)?;
        let request = Request::new(&id, op).map_err(|_| Failure::Invalid)?;
        write_request(&mut self.stream, &request).map_err(|_| Failure::Transport)?;
        let reply = read_reply(&mut self.stream).map_err(|_| Failure::Transport)?;
        if reply.id() != id {
            return Err(Failure::Transport);
        }
        let (wait, supported) = (reply.retry_after_s(), reply.supported());
        match reply.into_outcome() {
            Outcome::Success(body) => Ok((id, body)),
            Outcome::Failure(code) => Err(Failure::Refused(code, wait, supported)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_session_answers_authenticate() {
        assert!(admits_session(&ResultBody::Session {
            build: "0.2.6+synthetic".into()
        }));
        assert!(!admits_session(&ResultBody::Authenticated));
        assert!(!admits_session(&ResultBody::Shown));
    }
}
