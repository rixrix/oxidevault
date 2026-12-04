//! TOTP: read KeePassXC's storage formats, generate codes, write the `otp` URL form.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-9] [DES-API]

use crate::error::VaultError;
use crate::model::*;
use crate::vault::Vault;

/// Settings of the entry's TOTP, if it has one that can be parsed.
pub(crate) fn info(_vault: &Vault, _id: EntryId) -> Option<TotpInfo> {
    None
}

pub(crate) fn code(_vault: &Vault, _id: EntryId, _at_unix: u64) -> Result<TotpCode, VaultError> {
    Err(VaultError::NotImplemented("TOTP codes"))
}
pub(crate) fn set(_vault: &mut Vault, _id: EntryId, _otpauth_or_secret: &str) -> Result<bool, VaultError> {
    Err(VaultError::NotImplemented("setting TOTP"))
}
pub(crate) fn remove(_vault: &mut Vault, _id: EntryId) -> Result<bool, VaultError> {
    Err(VaultError::NotImplemented("removing TOTP"))
}
