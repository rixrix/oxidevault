//! Entry attachments.
//!
//! Adding or removing an attachment is an edit, as in KeePassXC: the previous version of the
//! entry goes into its history and the modification time is updated. History versions keep
//! their own reference to the attachment bytes, so they still work after the current version
//! drops the attachment.
//!
//! Attachment bytes never appear in errors or `Debug` output.
//! @see docs/specs/120-entries/spec.md [FR-4]
//! @see docs/specs/120-entries/design.md [DES-HISTORY]

use keepass::db::Value;

use crate::error::VaultError;
use crate::model::EntryId;
use crate::vault::Vault;

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
pub(crate) fn read(vault: &Vault, id: EntryId, name: &str) -> Result<Vec<u8>, VaultError> {
    let entry = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?;
    let attachment = entry
        .attachment_by_name(name)
        .ok_or_else(|| VaultError::InvalidOperation("This entry has no attachment with that name.".into()))?;
    Ok(attachment.data.get().clone())
}

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
/// Add an attachment. A name the entry already uses is refused (the user removes the old one
/// first). Returns `true` once the entry changed.
pub(crate) fn add(vault: &mut Vault, id: EntryId, name: &str, data: Vec<u8>) -> Result<bool, VaultError> {
    if name.trim().is_empty() {
        return Err(VaultError::InvalidOperation("An attachment needs a name.".into()));
    }
    let entry = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?;
    if entry.attachment_by_name(name).is_some() {
        return Err(VaultError::InvalidOperation(format!(
            "There is already an attachment named \"{name}\"."
        )));
    }
    let mut entry = vault.db.entry_mut(id).ok_or(VaultError::EntryNotFound)?;
    entry.track_changes().add_attachment(name, Value::unprotected(data));
    vault.finish_tracked_edit(id);
    Ok(true)
}

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
/// Remove an attachment by name. Returns `false` if the entry has none with that name.
pub(crate) fn remove(vault: &mut Vault, id: EntryId, name: &str) -> Result<bool, VaultError> {
    let entry = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?;
    if entry.attachment_by_name(name).is_none() {
        return Ok(false);
    }
    let mut entry = vault.db.entry_mut(id).ok_or(VaultError::EntryNotFound)?;
    entry.track_changes().edit(|e| {
        e.as_mut().remove_attachment_by_name(name);
    });
    vault.finish_tracked_edit(id);
    Ok(true)
}
