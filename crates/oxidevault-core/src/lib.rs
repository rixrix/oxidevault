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

#![cfg_attr(not(test), deny(clippy::expect_used, clippy::panic))]

mod attachments;
mod credentials;
mod entries;
mod error;
mod groups;
mod guard;
mod health;
mod history;
mod import;
mod kdf_limit;
mod model;
mod revision;
mod save;
mod search;
mod service;
mod settings;
mod totp;
mod transfer;
mod vault;

pub use error::{SaveError, UnlockError, VaultError};
pub use guard::{Preservation, PreservationIssue, PreservationIssueKind};
pub use health::{HealthEntry, HealthReport, HealthScan, VaultStatistics, is_weak_password};
pub use import::{
    CsvMapping, ImportEntry, ImportError, ImportFormat, ImportPlan, csv_headers, detect_format, read_export,
};
pub use model::*;
pub use service::{Command, Outcome, VaultService};
pub use settings::{KdfSettings, VaultSettings, VaultWarning, kdf_warnings, vault_warnings};
pub use vault::Vault;

/// Secret text that is wiped from memory when dropped.
pub type SecretString = zeroize::Zeroizing<String>;
