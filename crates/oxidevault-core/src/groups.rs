//! Group tree, group operations and the recycle bin.
//! @see docs/specs/120-entries/spec.md [FR-2]
//! @see docs/specs/120-entries/design.md [DES-TREE]

use keepass::db::{GroupRef, Times};

use crate::entries;
use crate::error::VaultError;
use crate::model::{GroupId, GroupNode};
use crate::vault::Vault;

/// KeePassXC's built-in icon numbers: recycle bin and the default group folder.
const RECYCLE_BIN_ICON: usize = 43;
const FOLDER_ICON: usize = 48;

/// Whether deleting recycles (KeePassXC treats a missing `RecycleBinEnabled` as enabled).
pub(crate) fn bin_enabled(vault: &Vault) -> bool {
    vault.db.meta.recyclebin_enabled.unwrap_or(true)
}

/// True if `group` is the recycle bin or lies inside it.
pub(crate) fn in_recycle_bin(vault: &Vault, group: GroupId) -> bool {
    let Some(bin) = vault.db.recycle_bin().map(|g| g.id()) else {
        return false;
    };
    is_self_or_descendant(vault, group, bin)
}

/// True if `group` is `ancestor` or lies below it.
fn is_self_or_descendant(vault: &Vault, group: GroupId, ancestor: GroupId) -> bool {
    let mut current = Some(group);
    while let Some(id) = current {
        if id == ancestor {
            return true;
        }
        current = vault.db.group(id).and_then(|g| g.parent().map(|p| p.id()));
    }
    false
}

/// The recycle bin group, created on first use like KeePassXC's `createRecycleBin`: a child of
/// the root named "Recycle Bin", icon 43, searching and auto-type disabled, recorded in meta.
pub(crate) fn ensure_recycle_bin(vault: &mut Vault) -> GroupId {
    if let Some(bin) = vault.db.recycle_bin() {
        return bin.id();
    }
    let mut root = vault.db.root_mut();
    let mut bin = root.add_group();
    bin.name = "Recycle Bin".into();
    bin.set_icon_builtin(RECYCLE_BIN_ICON);
    bin.enable_searching = Some(false);
    bin.enable_autotype = Some(false);
    let id = bin.id();
    vault.db.meta.recyclebin_uuid = Some(id.uuid());
    vault.db.meta.recyclebin_changed = Some(Times::now());
    id
}

fn node(group: &GroupRef<'_>, bin: Option<GroupId>) -> GroupNode {
    GroupNode {
        id: group.id(),
        name: group.name.clone(),
        entry_count: group.entries().count(),
        is_recycle_bin: Some(group.id()) == bin,
        children: group.groups().map(|g| node(&g, bin)).collect(),
    }
}

/// The whole group tree from the root, in stored order.
pub(crate) fn tree(vault: &Vault) -> Result<GroupNode, VaultError> {
    let bin = vault.db.recycle_bin().map(|g| g.id());
    Ok(node(&vault.db.root(), bin))
}

/// Count folders beneath the root, excluding the recycle bin and its descendants.
pub(crate) fn active_group_count(vault: &Vault) -> usize {
    fn below(group: &GroupRef<'_>, bin: Option<GroupId>) -> usize {
        group
            .groups()
            .filter(|child| Some(child.id()) != bin)
            .map(|child| 1 + below(&child, bin))
            .sum()
    }
    below(&vault.db.root(), vault.db.recycle_bin().map(|g| g.id()))
}

fn clean_name(name: &str) -> Result<String, VaultError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(VaultError::InvalidOperation("A group needs a name.".into()));
    }
    Ok(name.to_string())
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
/// New group under `parent` with fresh id and times and KeePassXC's default folder icon.
pub(crate) fn create(vault: &mut Vault, parent: GroupId, name: &str) -> Result<GroupId, VaultError> {
    let name = clean_name(name)?;
    let mut parent = vault.db.group_mut(parent).ok_or(VaultError::GroupNotFound)?;
    let mut group = parent.add_group();
    group.name = name;
    group.set_icon_builtin(FOLDER_ICON);
    let id = group.id();
    vault.dirty = true;
    Ok(id)
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
pub(crate) fn rename(vault: &mut Vault, id: GroupId, name: &str) -> Result<bool, VaultError> {
    let name = clean_name(name)?;
    let mut group = vault.db.group_mut(id).ok_or(VaultError::GroupNotFound)?;
    if group.name == name {
        return Ok(false);
    }
    group.track_changes().edit(|g| g.name = name);
    vault.dirty = true;
    Ok(true)
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
/// Move a group. Refuses the root and moves into the group itself or one of its descendants.
/// Updates `LocationChanged` and the previous-parent group. `false` if already there.
pub(crate) fn move_to(vault: &mut Vault, id: GroupId, to: GroupId) -> Result<bool, VaultError> {
    let group = vault.db.group(id).ok_or(VaultError::GroupNotFound)?;
    if vault.db.group(to).is_none() {
        return Err(VaultError::GroupNotFound);
    }
    let Some(parent) = group.parent().map(|p| p.id()) else {
        return Err(VaultError::InvalidOperation("The root group can't be moved.".into()));
    };
    if is_self_or_descendant(vault, to, id) {
        return Err(VaultError::InvalidOperation(
            "A group can't be moved into itself or one of its subgroups.".into(),
        ));
    }
    if parent == to {
        return Ok(false);
    }
    let mut group = vault.db.group_mut(id).ok_or(VaultError::GroupNotFound)?;
    group
        .track_changes()
        .move_to(to)
        .map_err(|_| VaultError::InvalidOperation("The group couldn't be moved.".into()))?;
    vault.dirty = true;
    Ok(true)
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
/// Recycle the group, or delete it permanently with everything inside it (each recorded as a
/// deleted object) if it is already in the bin, contains the bin, or the bin is disabled.
pub(crate) fn delete(vault: &mut Vault, id: GroupId) -> Result<bool, VaultError> {
    let group = vault.db.group(id).ok_or(VaultError::GroupNotFound)?;
    if group.parent().is_none() {
        return Err(VaultError::InvalidOperation("The root group can't be deleted.".into()));
    }
    let bin = vault.db.recycle_bin().map(|b| b.id());
    if bin == Some(id) {
        return Err(VaultError::InvalidOperation(
            "The recycle bin can't be deleted; empty it instead.".into(),
        ));
    }
    let holds_bin = bin.is_some_and(|b| is_self_or_descendant(vault, b, id));
    if bin_enabled(vault) && !in_recycle_bin(vault, id) && !holds_bin {
        let bin = ensure_recycle_bin(vault);
        let mut group = vault.db.group_mut(id).ok_or(VaultError::GroupNotFound)?;
        group
            .track_changes()
            .move_to(bin)
            .map_err(|_| VaultError::InvalidOperation("The group couldn't be moved.".into()))?;
    } else {
        let mut group = vault.db.group_mut(id).ok_or(VaultError::GroupNotFound)?;
        group
            .track_changes()
            .remove()
            .map_err(|_| VaultError::InvalidOperation("The root group can't be deleted.".into()))?;
    }
    vault.dirty = true;
    Ok(true)
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
/// Permanently delete everything in the recycle bin (the bin itself stays). Only acts when the
/// bin is enabled and exists, as KeePassXC does. `false` if there was nothing to delete.
pub(crate) fn empty_recycle_bin(vault: &mut Vault) -> Result<bool, VaultError> {
    if !bin_enabled(vault) {
        return Ok(false);
    }
    let Some(bin) = vault.db.recycle_bin() else {
        return Ok(false);
    };
    let entries: Vec<_> = bin.entries().map(|e| e.id()).collect();
    let subgroups: Vec<_> = bin.groups().map(|g| g.id()).collect();
    if entries.is_empty() && subgroups.is_empty() {
        return Ok(false);
    }
    for id in entries {
        entries::remove_permanently(vault, id)?;
    }
    for id in subgroups {
        if let Some(mut group) = vault.db.group_mut(id) {
            let _ = group.track_changes().remove();
        }
    }
    vault.dirty = true;
    Ok(true)
}
