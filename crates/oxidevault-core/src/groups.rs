//! Group tree, group operations and the recycle bin.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-3] [FR-5] [DES-API]

use crate::error::VaultError;
use crate::model::*;
use crate::vault::Vault;

pub(crate) fn tree(_vault: &Vault) -> Result<GroupNode, VaultError> {
    Err(VaultError::NotImplemented("the group tree"))
}
pub(crate) fn create(_vault: &mut Vault, _parent: GroupId, _name: &str) -> Result<GroupId, VaultError> {
    Err(VaultError::NotImplemented("creating groups"))
}
pub(crate) fn rename(_vault: &mut Vault, _id: GroupId, _name: &str) -> Result<bool, VaultError> {
    Err(VaultError::NotImplemented("renaming groups"))
}
pub(crate) fn move_to(_vault: &mut Vault, _id: GroupId, _to: GroupId) -> Result<bool, VaultError> {
    Err(VaultError::NotImplemented("moving groups"))
}
pub(crate) fn delete(_vault: &mut Vault, _id: GroupId) -> Result<bool, VaultError> {
    Err(VaultError::NotImplemented("deleting groups"))
}
pub(crate) fn empty_recycle_bin(_vault: &mut Vault) -> Result<bool, VaultError> {
    Err(VaultError::NotImplemented("emptying the recycle bin"))
}
