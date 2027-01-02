//! Terminal pair credential storage for the current macOS desktop installation.
// @see docs/specs/300-local-access/spec.md [FR-2] [NFR-1]
// @see docs/specs/300-local-access/design.md [DES-PAIR]

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::Path;

use nix::unistd::geteuid;
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

use crate::protocol::Bearer;
use crate::transport::private_dir;

const TERMINAL_PAIR: &str = "terminal.pair";

// @see docs/specs/300-local-access/spec.md [FR-2] [NFR-1]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// Load an existing pair token from a verified private, single-link regular file.
///
/// # Errors
/// Returns not-found for an unenrolled client; fails closed on other I/O or permission errors.
pub fn load(root: &Path) -> io::Result<Bearer> {
    let dir = private_dir(root, false)?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(dir.join(TERMINAL_PAIR))?;
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.uid() != geteuid().as_raw()
        || meta.mode() & 0o777 != 0o600
        || meta.len() != 64
    {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let mut text = Zeroizing::new(String::with_capacity(65));
    file.take(65).read_to_string(&mut text)?;
    Bearer::new(std::mem::take(&mut *text))
}

// @see docs/specs/300-local-access/spec.md [FR-2] [NFR-1]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// Durably replace the terminal pair token without modifying any symlink target.
///
/// # Errors
/// Returns an error if the private directory or atomic credential write fails.
pub fn save(root: &Path, bearer: &Bearer) -> io::Result<()> {
    let dir = private_dir(root, true)?;
    let mut staged = NamedTempFile::new_in(&dir)?;
    staged.write_all(bearer.expose().as_bytes())?;
    staged.as_file().sync_all()?;
    staged.persist(dir.join(TERMINAL_PAIR)).map_err(|e| e.error)?;
    File::open(&dir)?.sync_all()
}

/// Remove the terminal's local pair token from the private directory.
///
/// # Errors
/// Returns an error on filesystem failure. Desktop-side revocation is a separate operation.
pub fn remove(root: &Path) -> io::Result<()> {
    let dir = private_dir(root, false)?;
    fs::remove_file(dir.join(TERMINAL_PAIR))?;
    File::open(dir)?.sync_all()
}
