//! macOS local transport. A successful connection verifies the peer's effective OS
//! user and group. The broker still authenticates its role and pairing separately.
//!
//! The runtime directory serves a single desktop installation. Legitimate listeners
//! hold its guard for their entire lifetime, including socket cleanup. Software
//! controlling the same OS account can interfere with files the user owns.
// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]

use std::fs::{self, DirBuilder, File, Metadata, OpenOptions, Permissions, TryLockError};
use std::io::{self, ErrorKind};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::{
    DirBuilderExt as _, FileTypeExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _,
};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use nix::errno::Errno;
use nix::sys::socket::{MsgFlags, recv};
use nix::unistd::{getegid, geteuid, getpeereid};

const ENDPOINT: &str = "broker.sock";
const GUARD: &str = "broker.lock";

/// A desktop listener for the current OS user. Its drop removes only the socket
/// created by this instance. The guard file persists across restarts.
pub struct LocalListener {
    socket: UnixListener,
    path: PathBuf,
    identity: (u64, u64),
    _guard: File,
}

impl LocalListener {
    // @see docs/specs/300-local-access/spec.md [FR-3]
    // @see docs/specs/300-local-access/design.md [DES-WIRE]
    /// Create the listener in a user-private directory under an existing trusted parent.
    ///
    /// # Errors
    /// Returns an error for insecure paths, a live listener, or a platform I/O failure.
    pub fn bind(runtime_dir: &Path) -> io::Result<Self> {
        let dir = private_dir(runtime_dir, true)?;
        let guard = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
            .mode(0o600)
            .open(dir.join(GUARD))?;
        let meta = guard.metadata()?;
        if !meta.is_file() || !private_mode(&meta, 0o600) || meta.nlink() != 1 {
            return Err(denied());
        }
        match guard.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(ErrorKind::AddrInUse.into()),
            Err(TryLockError::Error(err)) => return Err(err),
        }

        let path = dir.join(ENDPOINT);
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                // A crash after bind but before chmod can leave an owner-created socket at
                // its initial umask. Prove it is stale under the guard before removing it.
                if !meta.file_type().is_socket() || meta.uid() != geteuid().as_raw() {
                    return Err(denied());
                }
                // The cooperating owner lock is free. Be conservative about sockets
                // left by other versions: leave any apparently live endpoint alone.
                match UnixStream::connect(&path) {
                    Err(err) if err.kind() == ErrorKind::ConnectionRefused => {}
                    Ok(_) => return Err(ErrorKind::AddrInUse.into()),
                    Err(err) => return Err(err),
                }
                unlink_owned_socket(&path, (meta.dev(), meta.ino()))?;
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let socket = UnixListener::bind(&path)?;
        let meta = fs::symlink_metadata(&path)?;
        let listener = Self {
            socket,
            path,
            identity: (meta.dev(), meta.ino()),
            _guard: guard,
        };
        fs::set_permissions(&listener.path, Permissions::from_mode(0o600))?;
        Ok(listener)
    }

    /// Accept a peer with matching effective user and group.
    ///
    /// # Errors
    /// Returns refusal before handing the stream to the caller if peer checks fail.
    pub fn accept(&self) -> io::Result<UnixStream> {
        let (stream, _) = self.socket.accept()?;
        // Darwin can inherit O_NONBLOCK from the listener. The framed reader runs
        // on a worker with its own deadline, independent of how acceptance is polled.
        stream.set_nonblocking(false)?;
        verify_peer(&stream)?;
        Ok(stream)
    }

    /// Configure nonblocking acceptance for a listener owned by a worker.
    ///
    /// # Errors
    /// Returns a platform I/O error if the mode cannot be changed.
    pub fn set_nonblocking(&self, enabled: bool) -> io::Result<()> {
        self.socket.set_nonblocking(enabled)
    }
}

impl Drop for LocalListener {
    fn drop(&mut self) {
        let _ = unlink_owned_socket(&self.path, self.identity);
    }
}

/// Connect to the existing desktop endpoint and verify its effective user and group.
///
/// # Errors
/// Returns an error for an unavailable desktop, an insecure endpoint or failed peer checks.
pub fn connect(runtime_dir: &Path) -> io::Result<UnixStream> {
    let path = private_dir(runtime_dir, false)?.join(ENDPOINT);
    let meta = fs::symlink_metadata(&path)?;
    if !meta.file_type().is_socket() || !private_mode(&meta, 0o600) {
        return Err(denied());
    }
    let stream = UnixStream::connect(path)?;
    verify_peer(&stream)?;
    Ok(stream)
}

/// Check whether the receive half has reached EOF without consuming any bytes.
/// Call immediately before dispatch. Later disconnects remain possible after handoff.
pub fn is_connected(stream: &UnixStream) -> bool {
    socket_state(stream).is_some()
}

/// A broker sends data only while the recipient is connected and waiting for this reply.
/// A second request buffered before the first response violates the one-request protocol.
pub fn awaiting_reply(stream: &UnixStream) -> bool {
    socket_state(stream) == Some(false)
}

/// None on EOF or failure, true for pending bytes, false for an idle connection.
fn socket_state(stream: &UnixStream) -> Option<bool> {
    loop {
        match recv(
            stream.as_raw_fd(),
            &mut [0u8],
            MsgFlags::MSG_PEEK | MsgFlags::MSG_DONTWAIT,
        ) {
            Ok(0) => return None,
            Ok(_) => return Some(true),
            Err(Errno::EINTR) => continue,
            Err(Errno::EAGAIN) => return Some(false),
            Err(_) => return None,
        }
    }
}
// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
fn verify_peer(stream: &UnixStream) -> io::Result<()> {
    let (uid, gid) = getpeereid(stream)?;
    if uid != geteuid() || gid != getegid() {
        return Err(denied());
    }
    Ok(())
}

pub(crate) fn private_dir(path: &Path, create: bool) -> io::Result<PathBuf> {
    if !path.is_absolute() {
        return Err(ErrorKind::InvalidInput.into());
    }
    let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
    let parent = path.parent().ok_or(ErrorKind::InvalidInput)?.canonicalize()?;
    let uid = geteuid().as_raw();
    for ancestor in parent.ancestors() {
        let meta = fs::metadata(ancestor)?;
        // A sticky, root-owned temporary directory is safe for an atomic mkdir;
        // an existing final directory must still belong to the current user.
        let shared_sticky = meta.uid() == 0 && meta.mode() & 0o1000 != 0;
        if !meta.is_dir() || (meta.uid() != uid && meta.uid() != 0) || (meta.mode() & 0o022 != 0 && !shared_sticky) {
            return Err(denied());
        }
    }
    let dir = parent.join(name);
    if create {
        match DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    let meta = fs::symlink_metadata(&dir)?;
    if !meta.is_dir() || !private_mode(&meta, 0o700) {
        return Err(denied());
    }
    Ok(dir)
}

fn unlink_owned_socket(path: &Path, identity: (u64, u64)) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.file_type().is_socket() || (meta.dev(), meta.ino()) != identity {
        return Err(denied());
    }
    fs::remove_file(path)
}

fn private_mode(meta: &Metadata, mode: u32) -> bool {
    meta.uid() == geteuid().as_raw() && meta.mode() & 0o777 == mode
}

fn denied() -> io::Error {
    ErrorKind::PermissionDenied.into()
}
