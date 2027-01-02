//! Listing and searching entries.
//! @see docs/specs/210-search-and-navigation/spec.md [FR-1]
//! @see docs/specs/210-search-and-navigation/design.md [DES-OVR]
//! @see docs/specs/120-entries/spec.md [NFR-1]
//! @see docs/specs/120-entries/design.md [DES-OVR]

use keepass::db::{GroupRef, fields};

use crate::entries;
use crate::error::VaultError;
use crate::groups;
use crate::model::{EntryId, EntrySummary, GroupId, SearchScope};
use crate::vault::Vault;

fn collect(group: &GroupRef<'_>, skip: Option<GroupId>, out: &mut Vec<EntryId>) {
    out.extend(group.entries().map(|e| e.id()));
    for child in group.groups() {
        if Some(child.id()) != skip {
            collect(&child, skip, out);
        }
    }
}

fn collect_all(group: &GroupRef<'_>, out: &mut Vec<EntryId>) {
    collect(group, None, out);
}

/// Current entries in group order, with the recycle bin excluded.
pub(crate) fn active_ids(vault: &Vault) -> Vec<EntryId> {
    let mut ids = Vec::new();
    collect(&vault.db.root(), vault.db.recycle_bin().map(|g| g.id()), &mut ids);
    ids
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-1]
// @see docs/specs/210-search-and-navigation/design.md [DES-OVR]
/// All tags in use outside the recycle bin, sorted, without duplicates.
pub(crate) fn tags(vault: &Vault) -> Result<Vec<String>, VaultError> {
    let mut tags: Vec<String> = list(vault, &SearchScope::All, "")?
        .into_iter()
        .flat_map(|e| e.tags)
        .collect();
    tags.sort();
    tags.dedup();
    Ok(tags)
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-1]
// @see docs/specs/210-search-and-navigation/design.md [DES-OVR]
/// Entries in `scope` matching `query`, in group order. An empty query matches everything.
/// Case-insensitive; every whitespace-separated term must match somewhere in the title,
/// username, URL, tags, group names, notes or custom field names. Protected values and custom
/// field values are never searched. Everything except `RecycleBin` excludes the bin, unless a
/// group inside the bin is itself the scope.
pub(crate) fn list(vault: &Vault, scope: &SearchScope, query: &str) -> Result<Vec<EntrySummary>, VaultError> {
    let bin = vault.db.recycle_bin().map(|g| g.id());
    let mut ids = Vec::new();
    match scope {
        SearchScope::All | SearchScope::Tag(_) => ids = active_ids(vault),
        SearchScope::Group(id) => {
            let group = vault.db.group(*id).ok_or(VaultError::GroupNotFound)?;
            if groups::in_recycle_bin(vault, *id) {
                collect_all(&group, &mut ids);
            } else {
                collect(&group, bin, &mut ids);
            }
        }
        SearchScope::RecycleBin => {
            if let Some(bin) = vault.db.recycle_bin() {
                collect_all(&bin, &mut ids);
            }
        }
    }

    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut out = Vec::new();
    for id in ids {
        let Some(entry) = vault.db.entry(id) else { continue };
        if let SearchScope::Tag(tag) = scope
            && !entry.tags.iter().any(|t| t.eq_ignore_ascii_case(tag))
        {
            continue;
        }
        let summary = entries::summary(&entry);
        if !terms.is_empty() {
            let mut parts: Vec<&str> = vec![&summary.title, &summary.username, &summary.url];
            parts.extend(summary.tags.iter().map(String::as_str));
            parts.extend(summary.group_path.iter().map(String::as_str));
            if let Some(notes) = entry.fields.get(fields::NOTES).filter(|v| !v.is_protected()) {
                parts.push(notes.get().as_str());
            }
            parts.extend(
                entry
                    .fields
                    .keys()
                    .filter(|k| !entries::STANDARD_FIELDS.contains(&k.as_str()))
                    .map(String::as_str),
            );
            let haystack = parts.join("\n").to_lowercase();
            if !terms.iter().all(|t| haystack.contains(t.as_str())) {
                continue;
            }
        }
        out.push(summary);
    }
    Ok(out)
}
