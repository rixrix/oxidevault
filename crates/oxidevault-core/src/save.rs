//! Atomic file replacement.
//!
//! The encrypted vault bytes are written to a temporary file in the same directory (so the
//! final rename stays on one filesystem), flushed to disk, given the original file's
//! permissions, read back and compared, and only then renamed over the original. If anything
//! fails before the rename, the temporary file is removed and the original is untouched.
//!
//! Only already-encrypted KDBX bytes are ever written; there are no plaintext temp files.
//!
//! @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [FR-6] [DES-SAVE]

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use crate::error::SaveError;

/// Test-only fault points, so tests can show the original survives a failed save.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// Fail after the temp file is fully written and synced, just before the rename.
    BeforeRename,
}

pub(crate) fn replace_atomically(
    target: &Path,
    bytes: &[u8],
    #[cfg(test)] fault: Option<Fault>,
) -> Result<(), SaveError> {
    let dir = target
        .parent()
        .ok_or_else(|| SaveError::Missing(target.to_path_buf()))?;
    let file_name = target
        .file_name()
        .ok_or_else(|| SaveError::Missing(target.to_path_buf()))?
        .to_string_lossy()
        .into_owned();
    let original_permissions = fs::metadata(target)?.permissions();

    let mut tmp = tempfile::Builder::new()
        .prefix(&format!(".{file_name}.ov-save-"))
        .suffix(".tmp")
        .tempfile_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?; // F_FULLFSYNC on macOS
    fs::set_permissions(tmp.path(), original_permissions)?;

    // Read back what actually reached the file.
    let mut written = Vec::with_capacity(bytes.len());
    File::open(tmp.path())?.read_to_end(&mut written)?;
    if written != bytes {
        return Err(SaveError::VerificationFailed);
    }

    #[cfg(test)]
    if fault == Some(Fault::BeforeRename) {
        return Err(SaveError::Io(std::io::Error::other("injected fault before rename")));
    }

    tmp.persist(target).map_err(|e| SaveError::Io(e.error))?;
    // Make the rename itself durable.
    File::open(dir)?.sync_all()?;
    Ok(())
}

/// Write a brand-new vault file. Same temp-file, sync and read-back steps as
/// [`replace_atomically`], but the final step refuses to replace anything: if `target` exists
/// (even if it appears while we write) nothing is changed and `AlreadyExists` is returned.
pub(crate) fn create_new(target: &Path, bytes: &[u8]) -> Result<(), SaveError> {
    let dir = match target.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let file_name = target
        .file_name()
        .ok_or_else(|| SaveError::Missing(target.to_path_buf()))?
        .to_string_lossy()
        .into_owned();
    let mut tmp = tempfile::Builder::new()
        .prefix(&format!(".{file_name}.ov-new-"))
        .suffix(".tmp")
        .tempfile_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    let mut written = Vec::with_capacity(bytes.len());
    File::open(tmp.path())?.read_to_end(&mut written)?;
    if written != bytes {
        return Err(SaveError::VerificationFailed);
    }
    tmp.persist_noclobber(target).map_err(|e| SaveError::Io(e.error))?;
    File::open(dir)?.sync_all()?;
    Ok(())
}
