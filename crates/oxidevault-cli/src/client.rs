//! One operating-system verified connection per terminal workflow.

use std::collections::BTreeMap;
use std::env;
use std::io::{self, BufRead as _, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use oxidevault_access::credential;
use oxidevault_access::protocol::{
    BindingState, Code, Operation, Outcome, Request, ResultBody, Role, read_reply, write_request,
};
use oxidevault_access::transport;

use crate::Failure;

pub(crate) fn root() -> Result<PathBuf, Failure> {
    let dir = env::var_os("OXIDEVAULT_ACCESS_DIR")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|dir| PathBuf::from(dir).join(".oxidevault")))
        .filter(|dir| dir.is_absolute())
        .ok_or_else(|| Failure::remote(Code::Unavailable))?;
    Ok(dir)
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

    pub(crate) fn authenticated() -> Result<Self, Failure> {
        let root = root()?;
        let mut this = Self::open(&root)?;
        let bearer = credential::load(&root).map_err(|_| Failure::remote(Code::Unpaired))?;
        let (_, reply) = this.request(Operation::Authenticate {
            role: Role::Terminal,
            bearer,
        })?;
        if !matches!(reply, ResultBody::Authenticated) {
            return Err(Failure::transport());
        }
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

pub(crate) fn pair() -> Result<(), Failure> {
    let root = root()?;
    let mut client = Client::open(&root)?;
    let (_, ResultBody::PairCode { code }) = client.request(Operation::PairBegin { role: Role::Terminal })? else {
        return Err(Failure::transport());
    };
    {
        let mut out = io::stdout().lock();
        writeln!(out, "Pairing code: {code}")
            .and_then(|()| writeln!(out, "Enter the matching code shown in OxideVault desktop:"))
            .and_then(|()| out.flush())
            .map_err(|_| Failure::transport())?;
    }
    let mut confirm = String::new();
    io::stdin()
        .lock()
        .take(9)
        .read_line(&mut confirm)
        .map_err(|_| Failure::transport())?;
    if confirm.trim_end_matches(['\r', '\n']) != code {
        return Err(Failure::remote(Code::Cancelled));
    }
    let (_, ResultBody::Paired { bearer }) = client.request(Operation::PairConfirm { code })? else {
        return Err(Failure::transport());
    };
    credential::save(&root, &bearer).map_err(|_| Failure::local(5, "could not store pair credential"))?;
    writeln!(io::stdout().lock(), "Terminal paired.").map_err(|_| Failure::transport())?;
    Ok(())
}

pub(crate) fn readiness(project: String) -> Result<BTreeMap<String, BindingState>, Failure> {
    let (_, ResultBody::Bindings { bindings }) =
        Client::authenticated()?.request(Operation::CheckBindings { project })?
    else {
        return Err(Failure::transport());
    };
    Ok(bindings)
}
