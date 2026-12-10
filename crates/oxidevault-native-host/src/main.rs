//! Chrome launches one host per native port. Validate its extension origin and limit messages
//! to browser operations. Pairing and authorization still belong to the desktop broker.

use std::io::{self, Read, Write};
use std::process::ExitCode;

use oxidevault_access::protocol::{self, Code, MAX_FRAME, Operation, Reply, Request, Role};
use zeroize::Zeroizing;

const ORIGIN: &str = "chrome-extension://bnalilkmbijhjcklmbgpdcbaldnjdfna/";

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

/// Chromium framing uses host byte order. The shared protocol has a fixed little-endian prefix.
fn read_native(input: &mut impl Read) -> io::Result<Request> {
    let mut prefix = [0; 4];
    input.read_exact(&mut prefix)?;
    let size = u32::from_ne_bytes(prefix);
    if size == 0 || size as usize > MAX_FRAME {
        return Err(invalid());
    }
    protocol::read_request(&mut size.to_le_bytes().as_slice().chain(input.take(u64::from(size))))
}

fn write_native(output: &mut impl Write, reply: &Reply) -> io::Result<()> {
    let mut frame = Zeroizing::new(Vec::new());
    protocol::write_reply(&mut *frame, reply)?;
    let size: u32 = (frame.len() - 4).try_into().map_err(|_| invalid())?;
    frame[..4].copy_from_slice(&size.to_ne_bytes());
    output.write_all(&frame)?;
    output.flush()
}

#[derive(Clone, Copy)]
enum Expected {
    Code,
    Bearer,
    Empty,
    Ticket,
    Login,
}

fn expected(operation: &Operation) -> Option<Expected> {
    match operation {
        Operation::PairBegin { role: Role::Browser } => Some(Expected::Code),
        Operation::PairConfirm { .. } => Some(Expected::Bearer),
        Operation::Authenticate {
            role: Role::Browser, ..
        }
        | Operation::FillAck { .. } => Some(Expected::Empty),
        Operation::PrepareFill { .. } => Some(Expected::Ticket),
        Operation::RedeemFill { .. } => Some(Expected::Login),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
mod desktop {
    use std::env;
    use std::net::Shutdown;
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use oxidevault_access::protocol::{Outcome, ResultBody};
    use oxidevault_access::transport;

    use super::{Code, Expected, Reply, Request, expected, invalid, io, protocol, read_native, write_native};

    type Pending = Arc<Mutex<Option<(String, Expected)>>>;

    fn input_loop(mut socket: UnixStream, pending: &Pending) -> io::Result<()> {
        let mut input = io::stdin().lock();
        loop {
            let request = read_native(&mut input)?;
            let Some(body) = expected(request.operation()) else {
                write_native(
                    &mut io::stdout().lock(),
                    &Reply::failure(request.id(), Code::WrongCapability)?,
                )?;
                return Err(invalid());
            };
            let mut slot = pending.lock().map_err(|_| invalid())?;
            if slot.is_some() {
                return Err(invalid());
            }
            *slot = Some((request.id().to_owned(), body));
            drop(slot);
            protocol::write_request(&mut socket, &request)?;
        }
    }

    pub(super) fn bridge(first: Request, first_kind: Expected) -> io::Result<()> {
        let root = env::var_os("OXIDEVAULT_ACCESS_DIR")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".oxidevault")));
        let socket = root
            .filter(|root| root.is_absolute())
            .and_then(|p| transport::connect(&p.join("ipc")).ok());
        let Some(mut socket) = socket else {
            return write_native(
                &mut io::stdout().lock(),
                &Reply::failure(first.id(), Code::Unavailable)?,
            );
        };
        let pending = Arc::new(Mutex::new(Some((first.id().to_owned(), first_kind))));
        protocol::write_request(&mut socket, &first)?;
        drop(first);
        let outgoing = socket.try_clone()?;
        let stop = socket.try_clone()?;
        let writer_state = Arc::clone(&pending);
        // Also watch Chrome's stdin during desktop consent. An abandoned browser port must
        // close the broker connection before an outstanding approval can deliver a response.
        std::thread::Builder::new()
            .name("browser-input".into())
            .spawn(move || {
                let _ = input_loop(outgoing, &writer_state);
                let _ = stop.shutdown(Shutdown::Both);
            })?;
        loop {
            let reply = protocol::read_reply(&mut socket)?;
            let mut slot = pending.lock().map_err(|_| invalid())?;
            let (id, kind) = slot.take().ok_or_else(invalid)?;
            let allowed = matches!(
                (kind, reply.outcome()),
                (_, Outcome::Failure(_))
                    | (Expected::Code, Outcome::Success(ResultBody::PairCode { .. }))
                    | (Expected::Bearer, Outcome::Success(ResultBody::Paired { .. }))
                    | (Expected::Empty, Outcome::Success(ResultBody::Authenticated))
                    | (Expected::Ticket, Outcome::Success(ResultBody::Ticket { .. }))
                    | (Expected::Login, Outcome::Success(ResultBody::Login { .. }))
            );
            if reply.id() != id || !allowed {
                return Err(invalid());
            }
            // Serialize clearing the slot and disclosing the corresponding reply.
            write_native(&mut io::stdout().lock(), &reply)?;
        }
    }
}

fn run() -> io::Result<()> {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new(ORIGIN)) {
        return Err(invalid());
    }
    let request = read_native(&mut io::stdin().lock())?;
    let Some(kind) = expected(request.operation()) else {
        return write_native(
            &mut io::stdout().lock(),
            &Reply::failure(request.id(), Code::WrongCapability)?,
        );
    };
    #[cfg(target_os = "macos")]
    {
        desktop::bridge(request, kind)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = kind;
        write_native(
            &mut io::stdout().lock(),
            &Reply::failure(request.id(), Code::Unavailable)?,
        )
    }
}

fn main() -> ExitCode {
    // stdout is a binary protocol, and a diagnostic must never reveal a request or credential.
    if run().is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
