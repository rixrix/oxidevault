//! OxideVault vault core.
//!
//! Unlocks KDBX 4.x vaults with a password, lists and searches entries, edits logins,
//! and saves atomically. It refuses to save any vault it can't re-write without losing data.
//!
//! This crate has no UI dependencies. KDBX parsing, crypto and serialisation come from the
//! [`keepass`] crate; this crate adds no cryptography of its own.
//!
//! @see docs/specs/vault-first-slice/vault-first-slice.md [DES-ARCH]

mod error;
mod guard;
mod save;
mod vault;

pub use error::{SaveError, UnlockError, VaultError};
pub use guard::{Preservation, PreservationIssue, PreservationIssueKind};
pub use keepass::db::EntryId;
pub use vault::{EntryDetail, EntrySummary, LoginEdit, Vault};

/// Secret text that is wiped from memory when dropped.
pub type SecretString = zeroize::Zeroizing<String>;
