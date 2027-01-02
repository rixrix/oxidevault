//! Error types. Messages never contain secrets or field values.
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]

use std::path::PathBuf;

use thiserror::Error;

use crate::guard::PreservationIssue;

/// Why a vault could not be unlocked.
#[derive(Debug, Error)]
pub enum UnlockError {
    #[error("Wrong password or key file.")]
    WrongPassword,
    #[error("Couldn't unlock this KeePass vault. The password or key file may be wrong, or the vault may be damaged.")]
    LegacyUnlockFailed,
    #[error("Enter a password or choose a key file.")]
    NoCredentials,
    #[error("Couldn't read the key file {path}: {reason}")]
    KeyFile { path: PathBuf, reason: String },
    #[error("Couldn't read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(
        "This vault asks for far more key-derivation work than any app would set, so OxideVault won't try to open it. \
         The file may be damaged."
    )]
    KdfTooCostly,
    #[error("This file isn't a vault OxideVault can open ({0}).")]
    UnsupportedFormat(String),
    #[error("The vault file is damaged or not a KeePass vault ({0}).")]
    Corrupt(String),
}

/// Failures while preparing, publishing or syncing an encrypted vault.
#[derive(Debug, Error)]
pub enum SaveError {
    #[error("This vault is open read-only: {}", summarize(.0))]
    ReadOnly(Vec<PreservationIssue>),
    #[error("The vault file changed on disk since it was unlocked. Reopen it before saving.")]
    ChangedOnDisk,
    #[error("Choose a new filename distinct from the original. Names ending in .old.kdbx are reserved for backups.")]
    ReservedDestination,
    #[error("A file already exists there. Choose a new filename for the copy.")]
    DestinationExists,
    #[error("The new file was created, but syncing its folder failed. Check the file before retrying: {0}")]
    CreatedButUnsynced(#[source] std::io::Error),
    #[error("The vault file is missing: {0}")]
    Missing(PathBuf),
    #[error("Couldn't encrypt the vault: {0}")]
    Serialize(String),
    #[error("Save check failed: the encrypted output didn't read back identically. Nothing was written.")]
    VerificationFailed,
    #[error("Couldn't back up the previous vault file, so nothing was saved: {0}")]
    Backup(#[source] std::io::Error),
    #[error("Couldn't write the vault: {0}")]
    Io(#[from] std::io::Error),
}

/// Errors from vault operations other than unlock and save.
#[derive(Debug, Error)]
pub enum VaultError {
    #[error("Entry not found.")]
    EntryNotFound,
    #[error("Group not found.")]
    GroupNotFound,
    #[error("History entries can't be edited.")]
    NotEditable,
    #[error("This vault is read-only.")]
    ReadOnly,
    #[error("{0}")]
    InvalidOperation(String),
    #[error(transparent)]
    Save(#[from] SaveError),
}

fn summarize(issues: &[PreservationIssue]) -> String {
    match issues.first() {
        None => "unknown reason".into(),
        Some(first) if issues.len() == 1 => first.to_string(),
        Some(first) => format!("{first} (and {} more)", issues.len() - 1),
    }
}
