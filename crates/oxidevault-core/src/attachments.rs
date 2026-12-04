//! Entry attachments.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-7] [DES-API]

use crate::error::VaultError;
use crate::model::*;
use crate::vault::Vault;

pub(crate) fn read(_vault: &Vault, _id: EntryId, _name: &str) -> Result<Vec<u8>, VaultError> {
    Err(VaultError::NotImplemented("reading attachments"))
}
pub(crate) fn add(_vault: &mut Vault, _id: EntryId, _name: &str, _data: Vec<u8>) -> Result<bool, VaultError> {
    Err(VaultError::NotImplemented("adding attachments"))
}
pub(crate) fn remove(_vault: &mut Vault, _id: EntryId, _name: &str) -> Result<bool, VaultError> {
    Err(VaultError::NotImplemented("removing attachments"))
}
