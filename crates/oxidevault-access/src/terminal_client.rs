//! Shared verified terminal connection. One request in flight per connection.
// @see docs/specs/300-local-access/spec.md [FR-3] [FR-2]
// @see docs/specs/300-local-access/design.md [DES-WIRE]

use crate::{
    build_id, credential,
    protocol::{Bearer, Code, Operation, Outcome, Request, ResultBody, Role, read_reply, write_request},
    transport,
};
use nix::libc;
use std::{
    io::{self, ErrorKind},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::Duration,
};

// @see docs/specs/300-local-access/spec.md [FR-3] [FR-4]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
/// What a failed connection attempt reported. It states what was seen and no cause: a
/// coding tool's sandbox and wrong permissions can give the same error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unreachable {
    NoSocket,
    NoListener,
    /// The system refused access, with its error number.
    Refused(i32),
    /// This client's own check of the socket or its folder failed.
    NotPrivate,
    Other,
}

impl Unreachable {
    /// The error number decides, not the kind: the kind of a refusal by the system and of a
    /// refusal by this client's own checks is the same, and only the first has a number.
    fn of(err: &io::Error) -> Self {
        match (err.raw_os_error(), err.kind()) {
            (Some(libc::ENOENT), _) => Self::NoSocket,
            (Some(libc::ECONNREFUSED), _) => Self::NoListener,
            (Some(number @ (libc::EPERM | libc::EACCES)), _) => Self::Refused(number),
            (None, ErrorKind::PermissionDenied | ErrorKind::InvalidInput) => Self::NotPrivate,
            _ => Self::Other,
        }
    }
}

#[derive(Debug)]
pub enum Failure {
    Unavailable(Unreachable),
    /// There is no pairing file.
    Unpaired,
    /// The pairing file exists, and it cannot be read or fails its checks.
    PairingUnreadable,
    Transport,
    Invalid,
    Refused(Code, Option<u32>, Option<u32>),
}

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
/// Whether the answer to `authenticate` admits the client: the version 4 `Session`. The bare
/// acknowledgement is the version 3 answer, and a version 4 desktop never sends it. Gives the
/// desktop's build.
fn admitted_build(reply: ResultBody) -> Option<String> {
    match reply {
        ResultBody::Session { build } => Some(build),
        _ => None,
    }
}

fn load(folder: &Path) -> Result<Bearer, Failure> {
    credential::load(folder).map_err(|err| match err.kind() {
        ErrorKind::NotFound => Failure::Unpaired,
        _ => Failure::PairingUnreadable,
    })
}

/// Whether `folder` holds a usable pairing file. The desktop may still have revoked it.
///
/// # Errors
/// `Unpaired` without a file, `PairingUnreadable` for one that fails its checks.
pub fn pairing(folder: &Path) -> Result<(), Failure> {
    load(folder).map(drop)
}

/// The path to name when this client's own check failed: the socket's folder when that
/// folder or one above it is at fault, otherwise the socket.
#[must_use]
pub fn unprivate_path(dir: &Path) -> PathBuf {
    let folder = dir.join("ipc");
    if transport::private_dir(&folder, false).is_err() {
        folder
    } else {
        folder.join("broker.sock")
    }
}

pub struct Client {
    stream: UnixStream,
    next: u64,
    desktop_build: Option<String>,
}

impl Client {
    pub fn open(dir: &Path, timeout: Duration) -> Result<Self, Failure> {
        let stream = transport::connect(&dir.join("ipc")).map_err(|err| Failure::Unavailable(Unreachable::of(&err)))?;

        stream.set_read_timeout(Some(timeout)).map_err(|_| Failure::Transport)?;
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|_| Failure::Transport)?;
        Ok(Self {
            stream,
            next: 1,
            desktop_build: None,
        })
    }

    // @see docs/specs/300-local-access/spec.md [FR-3]
    // @see docs/specs/300-local-access/design.md [DES-WIRE]
    /// Present the stored pair credential on this connection.
    pub fn authenticate(&mut self, folder: &Path) -> Result<(), Failure> {
        let bearer = load(folder)?;
        let (_, reply) = self.request(Operation::Authenticate {
            role: Role::Terminal,
            bearer,
            build: build_id::current(),
        })?;
        self.desktop_build = Some(admitted_build(reply).ok_or(Failure::Transport)?);
        Ok(())
    }

    /// The build that the desktop reported when it admitted this connection.
    #[must_use]
    pub fn desktop_build(&self) -> Option<&str> {
        self.desktop_build.as_deref()
    }

    // @see docs/specs/300-local-access/spec.md [FR-3]
    // @see docs/specs/300-local-access/design.md [DES-WIRE]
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

    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::net::UnixListener;

    use crate::transport::LocalListener;

    const WAIT: Duration = Duration::from_secs(1);

    #[test]
    fn only_a_session_answers_authenticate() {
        let build = "0.2.6+synthetic";
        assert_eq!(
            admitted_build(ResultBody::Session { build: build.into() }).as_deref(),
            Some(build)
        );
        assert_eq!(admitted_build(ResultBody::Authenticated), None);
        assert_eq!(admitted_build(ResultBody::Shown), None);
    }

    fn reason(dir: &Path) -> Unreachable {
        match Client::open(dir, WAIT) {
            Err(Failure::Unavailable(reason)) => reason,
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("connected"),
        }
    }

    fn private(dir: &Path) {
        fs::create_dir(dir).unwrap();
        fs::set_permissions(dir, Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn a_failed_connection_keeps_its_reason() {
        let root = tempfile::tempdir().unwrap();
        let ipc = root.path().join("ipc");
        assert_eq!(reason(root.path()), Unreachable::NoSocket);
        private(&ipc);
        assert_eq!(reason(root.path()), Unreachable::NoSocket);

        let socket = ipc.join("broker.sock");
        drop(UnixListener::bind(&socket).unwrap());
        fs::set_permissions(&socket, Permissions::from_mode(0o600)).unwrap();
        assert_eq!(reason(root.path()), Unreachable::NoListener);
        fs::set_permissions(&socket, Permissions::from_mode(0o644)).unwrap();
        assert_eq!(reason(root.path()), Unreachable::NotPrivate);
        assert_eq!(unprivate_path(root.path()), socket);
        fs::set_permissions(&socket, Permissions::from_mode(0o600)).unwrap();
        fs::set_permissions(&ipc, Permissions::from_mode(0o755)).unwrap();
        assert_eq!(reason(root.path()), Unreachable::NotPrivate);
        assert_eq!(unprivate_path(root.path()), ipc);
        assert_eq!(reason(Path::new("relative")), Unreachable::NotPrivate);
    }

    #[test]
    fn a_refusal_by_the_system_keeps_its_number() {
        let root = tempfile::tempdir().unwrap();
        let closed = root.path().join("closed");
        private(&closed);
        fs::set_permissions(&closed, Permissions::from_mode(0o000)).unwrap();
        let seen = reason(&closed);
        fs::set_permissions(&closed, Permissions::from_mode(0o700)).unwrap();
        assert_eq!(seen, Unreachable::Refused(libc::EACCES));
        for (number, expected) in [
            (libc::EPERM, Unreachable::Refused(libc::EPERM)),
            (libc::EMFILE, Unreachable::Other),
        ] {
            assert_eq!(Unreachable::of(&io::Error::from_raw_os_error(number)), expected);
        }
    }

    #[test]
    fn only_an_absent_pairing_file_reads_as_unpaired() {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), Permissions::from_mode(0o700)).unwrap();
        let _listener = LocalListener::bind(&root.path().join("ipc")).unwrap();
        let mut client = Client::open(root.path(), WAIT).unwrap();
        assert!(matches!(client.authenticate(root.path()), Err(Failure::Unpaired)));

        let file = root.path().join("terminal.pair");
        fs::write(&file, "5b".repeat(32)).unwrap();
        for mode in [0o644, 0o000] {
            fs::set_permissions(&file, Permissions::from_mode(mode)).unwrap();
            assert!(matches!(
                client.authenticate(root.path()),
                Err(Failure::PairingUnreadable)
            ));
        }
        assert_eq!(client.desktop_build(), None);
    }
}
