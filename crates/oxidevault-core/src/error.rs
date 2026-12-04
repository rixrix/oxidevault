//! Error types. Messages never contain secrets or field values.
//!
//! @see docs/specs/vault-first-slice/vault-first-slice.md [DES-ERR]

use std::path::PathBuf;

use thiserror::Error;

use crate::guard::PreservationIssue;

/// Why a vault could not be unlocked.
#[derive(Debug, Error)]
pub enum UnlockError {
    #[error("Wrong password, or the vault needs a key file this app doesn't support yet.")]
    WrongPassword,
    #[error("Couldn't read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("This file isn't a vault OxideVault can open ({0}).")]
    UnsupportedFormat(String),
    #[error("The vault file is damaged or not a KeePass vault ({0}).")]
    Corrupt(String),
}

/// Why a save did not happen. In every case the file on disk is left as it was.
#[derive(Debug, Error)]
pub enum SaveError {
    #[error("This vault is open read-only: {}", summarize(.0))]
    ReadOnly(Vec<PreservationIssue>),
    #[error("The vault file changed on disk since it was unlocked. Reopen it before saving.")]
    ChangedOnDisk,
    #[error("The vault file is missing: {0}")]
    Missing(PathBuf),
    #[error("Couldn't encrypt the vault: {0}")]
    Serialize(String),
    #[error("Save check failed: the encrypted output didn't read back identically. Nothing was written.")]
    VerificationFailed,
    #[error("Couldn't write the vault: {0}")]
    Io(#[from] std::io::Error),
}

/// Errors from vault operations other than unlock and save.
#[derive(Debug, Error)]
pub enum VaultError {
    #[error("Entry not found.")]
    EntryNotFound,
    #[error("History entries can't be edited.")]
    NotEditable,
}

fn summarize(issues: &[PreservationIssue]) -> String {
    match issues.first() {
        None => "unknown reason".into(),
        Some(first) if issues.len() == 1 => first.to_string(),
        Some(first) => format!("{first} (and {} more)", issues.len() - 1),
    }
}
