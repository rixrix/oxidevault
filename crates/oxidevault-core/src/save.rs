//! Atomic file replacement.
//!
//! The encrypted vault bytes are written to a temporary file in the same directory (so the
//! final rename stays on one filesystem), flushed to disk, given the original file's
//! permissions, read back and compared, and only then renamed over the original. If anything
//! fails before the rename, the temporary file is removed and the original is untouched.
//!
//! Only already-encrypted KDBX bytes are ever written; there are no plaintext temp files.
//!
//! Optionally the file being replaced is first copied, as it is (still encrypted), to
//! `<stem>.old.kdbx` beside it: one backup, replaced by the next save, with the vault's
//! permissions. If the backup can't be made the save stops before the vault is touched.
//! @see docs/specs/110-kdbx-storage/spec.md [FR-2] [NFR-1]
//! @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::error::SaveError;

/// Test-only fault points, so tests can show the original survives a failed save.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// Fail after the temp file is fully written and synced, just before the rename.
    BeforeRename,
    #[cfg(unix)]
    AfterCreate,
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-3]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
/// Where the backup of `target` goes: `work.kdbx` becomes `work.old.kdbx` in the same folder.
pub(crate) fn backup_path(target: &Path) -> Option<PathBuf> {
    let stem = target.file_stem()?.to_string_lossy();
    Some(target.with_file_name(format!("{stem}.old.kdbx")))
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-3]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
/// Write `previous` (the encrypted file about to be replaced) to the backup path: temp file in
/// the same folder, synced, same permissions as `target`, then renamed over any older backup.
fn write_backup(target: &Path, previous: &[u8]) -> Result<(), SaveError> {
    let backup = backup_path(target).ok_or_else(|| SaveError::Missing(target.to_path_buf()))?;
    let dir = backup
        .parent()
        .ok_or_else(|| SaveError::Missing(target.to_path_buf()))?;
    let permissions = fs::metadata(target)?.permissions();
    let mut tmp = tempfile::Builder::new()
        .prefix(".ov-backup-")
        .suffix(".tmp")
        .tempfile_in(dir)?;
    tmp.write_all(previous)?;
    tmp.as_file().sync_all()?;
    fs::set_permissions(tmp.path(), permissions)?;
    tmp.persist(&backup).map_err(|e| SaveError::Io(e.error))?;
    Ok(())
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-2]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
/// Replace `target` with `bytes`. With `backup_of` set to the file's current contents, those
/// are saved as the backup first (just before the rename, after `bytes` has been verified).
pub(crate) fn replace_atomically(
    target: &Path,
    bytes: &[u8],
    backup_of: Option<&[u8]>,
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

    if let Some(previous) = backup_of {
        write_backup(target, previous).map_err(|e| match e {
            SaveError::Io(source) => SaveError::Backup(source),
            other => other,
        })?;
    }

    tmp.persist(target).map_err(|e| SaveError::Io(e.error))?;
    // Unix can sync the directory entry after rename. Windows does not allow
    // opening a directory with the standard File API.
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-4]
// @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]
/// Write a brand-new vault file. Same temp-file, sync and read-back steps as
/// [`replace_atomically`], but the final step refuses to replace anything: if `target` exists
/// (even if it appears while we write) nothing is changed and `AlreadyExists` is returned.
pub(crate) fn create_new(target: &Path, bytes: &[u8], #[cfg(test)] fault: Option<Fault>) -> Result<(), SaveError> {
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
    #[cfg(test)]
    if fault == Some(Fault::BeforeRename) {
        return Err(SaveError::Io(std::io::Error::other(
            "injected fault before publication",
        )));
    }
    tmp.persist_noclobber(target).map_err(|e| SaveError::Io(e.error))?;
    #[cfg(all(test, unix))]
    if fault == Some(Fault::AfterCreate) {
        return Err(SaveError::CreatedButUnsynced(std::io::Error::other(
            "injected directory sync failure",
        )));
    }
    #[cfg(unix)]
    File::open(dir)
        .and_then(|folder| folder.sync_all())
        .map_err(SaveError::CreatedButUnsynced)?;
    Ok(())
}
