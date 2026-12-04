//! OxideVault vault core.
//!
//! Unlocks KDBX vaults, and reads and edits them through one command interface
//! ([`VaultService`]). Saves are atomic and refused for any vault that can't be re-written
//! without losing data.
//!
//! This crate has no UI dependencies. KDBX parsing, crypto and serialisation come from the
//! [`keepass`] crate; this crate adds no cryptography of its own.
//!
//! @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [DES-ARCH]
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [DES-ARCH]

mod attachments;
mod credentials;
mod entries;
mod error;
mod groups;
mod guard;
mod history;
mod model;
mod save;
mod search;
mod service;
mod totp;
mod vault;

pub use error::{SaveError, UnlockError, VaultError};
pub use guard::{Preservation, PreservationIssue, PreservationIssueKind};
pub use model::*;
pub use service::{Command, Outcome, VaultService};
pub use vault::Vault;

/// Secret text that is wiped from memory when dropped.
pub type SecretString = zeroize::Zeroizing<String>;
