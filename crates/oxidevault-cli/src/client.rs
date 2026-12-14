//! One operating-system verified connection per terminal workflow.
//!
//! A terminal session may act as its own named client. `OXIDEVAULT_CLIENT=<label>` selects
//! a token file of its own, `clients/<label>/terminal.pair` in the local access folder,
//! which `oxidevault_access::credential` checks as it checks the default one: a private
//! folder, the current owner, mode 0600 and one link. The label is checked with the
//! protocol's own rule before any file or socket is touched.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-17] [DES-MULTI]

use std::fs::{DirBuilder, OpenOptions};
use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write};
use std::os::unix::fs::DirBuilderExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use oxidevault_access::credential;
use oxidevault_access::protocol::{Code, Operation, Outcome, Request, ResultBody, Role, read_reply, write_request};
use oxidevault_access::template::valid_client_label;
use oxidevault_access::transport;
use zeroize::Zeroizing;

use crate::{Failure, guide};

pub(crate) fn root() -> Result<PathBuf, Failure> {
    guide::access_root().ok_or_else(|| Failure::remote(Code::Unavailable))
}

/// The folder name of the per-session token files, inside the local access folder.
const CLIENTS: &str = "clients";

static LABEL: OnceLock<Option<String>> = OnceLock::new();

/// Read `OXIDEVAULT_CLIENT` once, and refuse a label the protocol would refuse. Nothing
/// is opened before this has passed. An unset variable is the default client.
pub(crate) fn select_label() -> Result<(), Failure> {
    let label = match std::env::var("OXIDEVAULT_CLIENT") {
        Err(std::env::VarError::NotPresent) => None,
        Ok(text) if valid_client_label(&text) => Some(text),
        _ => return Err(Failure::input("invalid client label").with_next(guide::client_rule())),
    };
    let _ = LABEL.set(label);
    Ok(())
}

/// The chosen client label, if any. `None` is the default client.
pub(crate) fn current_label() -> Option<&'static str> {
    LABEL.get().and_then(Option::as_deref)
}

/// The folder whose `terminal.pair` is this session's token file.
fn token_root() -> Result<PathBuf, Failure> {
    let root = root()?;
    Ok(match current_label() {
        Some(label) => root.join(CLIENTS).join(label),
        None => root,
    })
}

/// Make the folder that holds the per-session token folders, private to this user.
fn prepare_token_root(root: &Path) -> std::io::Result<()> {
    if current_label().is_none() {
        return Ok(());
    }
    match DirBuilder::new().mode(0o700).create(root.join(CLIENTS)) {
        Err(err) if err.kind() != ErrorKind::AlreadyExists => Err(err),
        _ => Ok(()),
    }
}

/// Whether this session holds a pair credential. The desktop may still have revoked it.
pub(crate) fn has_credential() -> bool {
    token_root().is_ok_and(|root| credential::load(&root).is_ok())
}

/// Whether the answer to `authenticate` admits the client: the version 4 `Session`. The bare
/// acknowledgement is the version 3 answer, and a version 4 desktop never sends it. The
/// desktop's build is not read yet.
///
/// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [NFR-2] [DES-API]
fn admits_session(reply: &ResultBody) -> bool {
    matches!(reply, ResultBody::Session { .. })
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
        let bearer = credential::load(&token_root()?).map_err(|_| Failure::remote(Code::Unpaired))?;
        let (_, reply) = self.request(Operation::Authenticate {
            role: Role::Terminal,
            bearer,
            // The package version stands in until the build identifier is derived.
            build: env!("CARGO_PKG_VERSION").into(),
        })?;
        if !admits_session(&reply) {
            return Err(Failure::transport());
        }
        Ok(())
    }

    pub(crate) fn authenticated() -> Result<Self, Failure> {
        let mut this = Self::connect()?;
        this.authenticate()?;
        Ok(this)
    }

    /// [`Self::request`] for an operation a person may have to answer in the desktop. `waiting`
    /// is said on stderr only when no answer has come after `after`, so a request that is
    /// answered at once, such as one a timed approval covers, never claims to wait. The line is
    /// written while the answer is held back, so it can never follow the answer.
    pub(crate) fn request_asking(
        &mut self,
        op: Operation,
        after: Duration,
        waiting: &str,
    ) -> Result<(String, ResultBody), Failure> {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let notifier = {
            let (gate, text) = (Arc::clone(&gate), waiting.to_owned());
            thread::spawn(move || {
                let (answered, bell) = &*gate;
                let held = answered.lock().unwrap_or_else(PoisonError::into_inner);
                let (held, _) = bell
                    .wait_timeout_while(held, after, |answered| !*answered)
                    .unwrap_or_else(PoisonError::into_inner);
                if !*held {
                    guide::note(&text);
                }
            })
        };
        let result = self.request(op);
        {
            let (answered, bell) = &*gate;
            *answered.lock().unwrap_or_else(PoisonError::into_inner) = true;
            bell.notify_all();
        }
        let _ = notifier.join();
        result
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
        let (wait, supported) = (reply.retry_after_s(), reply.supported());
        match reply.into_outcome() {
            Outcome::Success(body) => Ok((id, body)),
            Outcome::Failure(code) => Err(Failure::refusal(code, wait, supported)),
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
            Failure::local(3, "pairing requires an interactive terminal").with_next(guide::Guidance::new(
                "open a terminal window and run `oxidevault-cli pair`.",
            ))
        })?;
    let begun = client
        .request(Operation::PairBegin {
            role: Role::Terminal,
            label: current_label().map(str::to_owned),
        })
        .map_err(|err| {
            // The desktop refuses enrollment outside its pairing window.
            if err.remote == Some(Code::Denied) {
                err.with_next(guide::no_pairing_window())
            } else {
                err
            }
        })?;
    let (_, ResultBody::PairCode { code }) = begun else {
        return Err(Failure::transport());
    };
    writeln!(tty, "Pairing code: {code}")
        .and_then(|()| current_label().map_or(Ok(()), |label| writeln!(tty, "Client label: {label}")))
        .and_then(|()| writeln!(tty, "Enter the matching code shown in OxideVault desktop:"))
        .and_then(|()| tty.flush())
        .map_err(|_| Failure::transport())?;
    let mut confirm = Zeroizing::new(String::new());
    BufReader::new(tty.take(9))
        .read_line(&mut confirm)
        .map_err(|_| Failure::transport())?;
    if confirm.trim_end_matches(['\r', '\n']) != code {
        return Err(Failure::remote(Code::Cancelled).with_next(guide::code_mismatch()));
    }
    let (_, ResultBody::Paired { bearer }) = client.request(Operation::PairConfirm { code })? else {
        return Err(Failure::transport());
    };
    let target = token_root()?;
    let stored = prepare_token_root(&root).and_then(|()| credential::save(&target, &bearer));
    stored.map_err(|_| Failure::local(5, "could not store pair credential"))?;
    match current_label() {
        Some(label) => writeln!(out, "Terminal paired as \"{label}\"."),
        None => writeln!(out, "Terminal paired."),
    }
    .map_err(|_| Failure::transport())?;
    Ok(())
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
