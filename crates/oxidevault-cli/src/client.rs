//! One operating-system verified connection per terminal workflow.

use std::fs::OpenOptions;
use std::io::{BufRead as _, BufReader, Read as _, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use oxidevault_access::credential;
use oxidevault_access::protocol::{Code, Operation, Outcome, Request, ResultBody, Role, read_reply, write_request};
use oxidevault_access::transport;
use zeroize::Zeroizing;

use crate::{Failure, guide};

pub(crate) fn root() -> Result<PathBuf, Failure> {
    guide::access_root().ok_or_else(|| Failure::remote(Code::Unavailable))
}

/// Whether this profile holds a pair credential. The desktop may still have revoked it.
pub(crate) fn has_credential() -> bool {
    root().is_ok_and(|root| credential::load(&root).is_ok())
}

pub(crate) struct Client {
    stream: UnixStream,
    next: u64,
}

impl Client {
    fn open(dir: &Path) -> Result<Self, Failure> {
        let stream = transport::connect(&dir.join("ipc")).map_err(|_| Failure::remote(Code::Unavailable))?;
        // A user can spend up to two minutes completing enrollment.
        stream
            .set_read_timeout(Some(Duration::from_secs(130)))
            .map_err(|_| Failure::transport())?;
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|_| Failure::transport())?;
        Ok(Self { stream, next: 1 })
    }

    /// Reach the desktop endpoint without presenting a credential.
    pub(crate) fn connect() -> Result<Self, Failure> {
        Self::open(&root()?)
    }

    /// Present the stored pair credential on this connection.
    pub(crate) fn authenticate(&mut self) -> Result<(), Failure> {
        let bearer = credential::load(&root()?).map_err(|_| Failure::remote(Code::Unpaired))?;
        let (_, reply) = self.request(Operation::Authenticate {
            role: Role::Terminal,
            bearer,
        })?;
        if !matches!(reply, ResultBody::Authenticated) {
            return Err(Failure::transport());
        }
        Ok(())
    }

    pub(crate) fn authenticated() -> Result<Self, Failure> {
        let mut this = Self::connect()?;
        this.authenticate()?;
        Ok(this)
    }

    pub(crate) fn request(&mut self, op: Operation) -> Result<(String, ResultBody), Failure> {
        let id = format!("r{}", self.next);
        self.next = self.next.checked_add(1).ok_or_else(Failure::transport)?;
        let request = Request::new(&id, op).map_err(|_| Failure::input("invalid operation parameters"))?;
        write_request(&mut self.stream, &request).map_err(|_| Failure::transport())?;
        let reply = read_reply(&mut self.stream).map_err(|_| Failure::transport())?;
        if reply.id() != id {
            return Err(Failure::transport());
        }
        match reply.into_outcome() {
            Outcome::Success(body) => Ok((id, body)),
            Outcome::Failure(code) => Err(Failure::remote(code)),
        }
    }
}

/// Enroll through the controlling terminal. Only the completion status goes to `out`.
pub(crate) fn pair(out: &mut impl Write) -> Result<(), Failure> {
    let root = root()?;
    let mut client = Client::open(&root)?;
    // A redirected standard stream may be recorded by an editor or consumed by another process.
    // Open before requesting a code so unattended commands cannot reserve an enrollment.
    let mut tty = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|_| {
            Failure::local(3, "pairing requires an interactive terminal")
                .with_next("Next step: open a terminal window and run `oxidevault-cli pair`.".into())
        })?;
    let begun = client
        .request(Operation::PairBegin { role: Role::Terminal })
        .map_err(|err| {
            // The desktop refuses enrollment outside its pairing window.
            if err.remote == Some(Code::Denied) {
                err.with_next(guide::NO_PAIRING_WINDOW.into())
            } else {
                err
            }
        })?;
    let (_, ResultBody::PairCode { code }) = begun else {
        return Err(Failure::transport());
    };
    writeln!(tty, "Pairing code: {code}")
        .and_then(|()| writeln!(tty, "Enter the matching code shown in OxideVault desktop:"))
        .and_then(|()| tty.flush())
        .map_err(|_| Failure::transport())?;
    let mut confirm = Zeroizing::new(String::new());
    BufReader::new(tty.take(9))
        .read_line(&mut confirm)
        .map_err(|_| Failure::transport())?;
    if confirm.trim_end_matches(['\r', '\n']) != code {
        return Err(Failure::remote(Code::Cancelled).with_next(guide::CODE_MISMATCH.into()));
    }
    let (_, ResultBody::Paired { bearer }) = client.request(Operation::PairConfirm { code })? else {
        return Err(Failure::transport());
    };
    credential::save(&root, &bearer).map_err(|_| Failure::local(5, "could not store pair credential"))?;
    writeln!(out, "Terminal paired.").map_err(|_| Failure::transport())?;
    Ok(())
}
