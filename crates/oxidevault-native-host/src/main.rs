// OxideVault · rixrix/oxidevault · OVLT-4F564C54
//! A browser launches one host per native port. Validate the calling extension and limit
//! messages to browser operations. Pairing and authorization still belong to the desktop broker.
// @see docs/specs/430-browser-fill/spec.md [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-HOST]

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use oxidevault_access::protocol::{self, Code, Incoming, MAX_FRAME, Operation, Reply, Request, Role};
use zeroize::Zeroizing;

const ORIGIN: &str = "chrome-extension://bnalilkmbijhjcklmbgpdcbaldnjdfna/";
const GECKO_ID: &str = "browser@oxidevault.dev";
const MANIFEST: &str = "dev.oxidevault.browser.json";

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

// @see docs/specs/430-browser-fill/spec.md [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-HOST]
/// Accept the two launch forms and nothing else. `arguments` excludes the program name.
///
/// Chromium passes the calling origin first. On Windows it may add one window handle
/// argument. Firefox passes the absolute path of the host manifest first and the extension
/// identifier second. Neither form proves the parent is a browser, so the pair credential
/// and the desktop approval remain the controls.
fn caller_allowed(arguments: &[OsString]) -> bool {
    match arguments {
        [origin] => origin == ORIGIN,
        #[cfg(windows)]
        [first, second] if first == ORIGIN => second
            .to_str()
            .and_then(|handle| handle.strip_prefix("--parent-window="))
            .is_some_and(|handle| !handle.is_empty() && handle.bytes().all(|b| b.is_ascii_digit())),
        [manifest, extension] => {
            let manifest = Path::new(manifest);
            extension == GECKO_ID && manifest.is_absolute() && manifest.file_name().is_some_and(|name| name == MANIFEST)
        }
        _ => false,
    }
}

// @see docs/specs/430-browser-fill/spec.md [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-HOST]
/// Browser framing uses host byte order. The shared protocol has a fixed little-endian prefix.
fn read_native(input: &mut impl Read) -> io::Result<Incoming> {
    let mut prefix = [0; 4];
    input.read_exact(&mut prefix)?;
    let size = u32::from_ne_bytes(prefix);
    if size == 0 || size as usize > MAX_FRAME {
        return Err(invalid());
    }
    protocol::read_incoming(&mut size.to_le_bytes().as_slice().chain(input.take(u64::from(size))))
}

fn write_frame(output: &mut impl Write, mut frame: Zeroizing<Vec<u8>>) -> io::Result<()> {
    let size: u32 = frame
        .len()
        .checked_sub(4)
        .ok_or_else(invalid)?
        .try_into()
        .map_err(|_| invalid())?;
    frame[..4].copy_from_slice(&size.to_ne_bytes());
    output.write_all(&frame)?;
    output.flush()
}

fn write_native(output: &mut impl Write, reply: &Reply) -> io::Result<()> {
    let mut frame = Zeroizing::new(Vec::new());
    protocol::write_reply(&mut *frame, reply)?;
    write_frame(output, frame)
}

/// Read one request. An extension in another protocol version gets a refusal it can show,
/// then the port closes. Standard output is locked only to write that refusal: the reply
/// thread must be able to write while this read waits.
fn read_supported(input: &mut impl Read) -> io::Result<Request> {
    match read_native(input)? {
        Incoming::Request(request) => Ok(request),
        Incoming::UnsupportedVersion { id, version } => {
            let mut frame = Zeroizing::new(Vec::new());
            protocol::write_unsupported_version(&mut *frame, &id, version)?;
            write_frame(&mut io::stdout().lock(), frame)?;
            Err(invalid())
        }
    }
}

#[derive(Clone, Copy)]
enum Expected {
    Code,
    Bearer,
    /// The empty acknowledgement of `fill_ack`.
    Empty,
    /// The version 4 answer to `authenticate`. The bare acknowledgement of version 3 is not one.
    Session,
    Ticket,
    Login,
}

// @see docs/specs/430-browser-fill/spec.md [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-HOST]
/// Whether the desktop's outcome is a kind that the request allows. A failure always is.
/// The build a `Session` carries is passed on to the browser as it is, and nothing else.
///
#[cfg(any(target_os = "macos", test))]
fn admits(kind: Expected, outcome: &protocol::Outcome) -> bool {
    use protocol::{Outcome, ResultBody};
    matches!(
        (kind, outcome),
        (_, Outcome::Failure(_))
            | (Expected::Code, Outcome::Success(ResultBody::PairCode { .. }))
            | (Expected::Bearer, Outcome::Success(ResultBody::Paired { .. }))
            | (Expected::Empty, Outcome::Success(ResultBody::Authenticated))
            | (Expected::Session, Outcome::Success(ResultBody::Session { .. }))
            | (Expected::Ticket, Outcome::Success(ResultBody::Ticket { .. }))
            | (Expected::Login, Outcome::Success(ResultBody::Login { .. }))
    )
}

// @see docs/specs/430-browser-fill/spec.md [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-HOST]
fn expected(operation: &Operation) -> Option<Expected> {
    match operation {
        // The label is a display hint only. Older clients omit it.
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Browser,
            label,
        } if matches!(label.as_deref(), None | Some("firefox" | "chromium")) => Some(Expected::Code),
        Operation::PairConfirm { .. } => Some(Expected::Bearer),
        Operation::Authenticate {
            role: Role::Browser, ..
        } => Some(Expected::Session),
        Operation::FillAck { .. } => Some(Expected::Empty),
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

    use oxidevault_access::transport;

    use super::{Code, Expected, Reply, Request, expected, invalid, io, protocol, read_supported, write_native};

    type Pending = Arc<Mutex<Option<(String, Expected)>>>;

    fn input_loop(mut socket: UnixStream, pending: &Pending) -> io::Result<()> {
        let mut input = io::stdin().lock();
        loop {
            let request = read_supported(&mut input)?;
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

    // @see docs/specs/430-browser-fill/spec.md [NFR-1] [NFR-2]
    // @see docs/specs/430-browser-fill/design.md [DES-HOST]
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
        // Also watch the browser's stdin during desktop consent. An abandoned browser port must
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
            let allowed = super::admits(kind, reply.outcome());
            if reply.id() != id || !allowed {
                return Err(invalid());
            }
            // Serialize clearing the slot and disclosing the corresponding reply.
            write_native(&mut io::stdout().lock(), &reply)?;
        }
    }
}

fn run() -> io::Result<()> {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    if !caller_allowed(&arguments) {
        return Err(invalid());
    }
    let request = read_supported(&mut io::stdin().lock())?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{Outcome, ResultBody};

    #[test]
    fn a_session_admits_authenticate_and_nothing_else_does() {
        let session = Outcome::Success(ResultBody::Session {
            build: "0.2.6+synthetic".into(),
        });
        let bare = Outcome::Success(ResultBody::Authenticated);
        let shown = Outcome::Success(ResultBody::Shown);
        assert!(admits(Expected::Session, &session));
        assert!(!admits(Expected::Session, &bare));
        assert!(!admits(Expected::Session, &shown));
        // A session answers no other request, and a failure answers any.
        assert!(!admits(Expected::Empty, &session));
        assert!(admits(Expected::Empty, &bare));
        assert!(admits(Expected::Session, &Outcome::Failure(Code::Unpaired)));
    }

    fn allowed(arguments: &[&str]) -> bool {
        caller_allowed(&arguments.iter().map(OsString::from).collect::<Vec<_>>())
    }

    const PATH: &str = "/synthetic/Mozilla/NativeMessagingHosts/dev.oxidevault.browser.json";

    #[test]
    fn accepts_the_chromium_and_firefox_launch_forms() {
        assert!(allowed(&[ORIGIN]));
        assert_eq!(allowed(&[ORIGIN, "--parent-window=0"]), cfg!(windows));
        assert_eq!(allowed(&[ORIGIN, "--parent-window=1312"]), cfg!(windows));
        assert!(allowed(&[PATH, GECKO_ID]));
    }

    #[test]
    fn rejects_every_other_launch_form() {
        let no_slash = ORIGIN.trim_end_matches('/');
        for arguments in [
            &[][..],
            &[""],
            &["chrome-extension://different/"],
            &[no_slash],
            &["chrome-extension://BNALILKMBIJHJCKLMBGPDCBALDNJDFNA/"],
            &[ORIGIN, ORIGIN],
            &[ORIGIN, "extra"],
            &[ORIGIN, "--parent-window="],
            &[ORIGIN, "--parent-window=1 --other"],
            &[ORIGIN, "--parent-window=1", "extra"],
            // The Firefox identifier alone, or in the Chromium position.
            &[GECKO_ID],
            &[GECKO_ID, PATH],
            &[PATH],
            &[PATH, "other@oxidevault.dev"],
            &[PATH, "BROWSER@oxidevault.dev"],
            &[PATH, GECKO_ID, "extra"],
            // A Chromium origin in the Firefox position.
            &[PATH, ORIGIN],
            &[ORIGIN, GECKO_ID],
            // The manifest must be this host's own, named by an absolute path.
            &["dev.oxidevault.browser.json", GECKO_ID],
            &["/synthetic/other.json", GECKO_ID],
            &["/synthetic/dev.oxidevault.browser.json/", ORIGIN],
            &["/synthetic/dev.oxidevault.browser.json.bak", GECKO_ID],
            &["", GECKO_ID],
        ] {
            assert!(!allowed(arguments), "{arguments:?} must be rejected");
        }
    }
}
