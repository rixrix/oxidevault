//! Entry history: earlier versions of an entry.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-8] [DES-API]

use crate::error::VaultError;
use crate::model::*;
use crate::vault::Vault;

pub(crate) fn list(_vault: &Vault, _id: EntryId) -> Result<Vec<HistoryItem>, VaultError> {
    Err(VaultError::NotImplemented("entry history"))
}
pub(crate) fn version(_vault: &Vault, _id: EntryId, _index: usize) -> Result<EntryDetail, VaultError> {
    Err(VaultError::NotImplemented("viewing a history version"))
}
pub(crate) fn restore(_vault: &mut Vault, _id: EntryId, _index: usize) -> Result<bool, VaultError> {
    Err(VaultError::NotImplemented("restoring a history version"))
}
