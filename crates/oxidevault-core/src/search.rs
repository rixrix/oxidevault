//! Listing and searching entries.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-10] [DES-DATA]

use keepass::db::GroupRef;

use crate::entries;
use crate::error::VaultError;
use crate::model::*;
use crate::vault::Vault;

/// Entries in `scope` matching `query`, in group order. An empty query matches everything.
/// Case-insensitive; every whitespace-separated term must match somewhere in the title,
/// username, URL, tags or group names. Protected values are never searched.
pub(crate) fn list(vault: &Vault, scope: &SearchScope, query: &str) -> Result<Vec<EntrySummary>, VaultError> {
    if *scope != SearchScope::All {
        return Err(VaultError::NotImplemented("searching within a group, tag or the recycle bin"));
    }
    let recycle_bin = vault.db.recycle_bin().map(|g| g.id());
    let mut all = Vec::new();
    collect(vault.db.root(), recycle_bin, &mut all);

    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if terms.is_empty() {
        return Ok(all);
    }
    Ok(all
        .into_iter()
        .filter(|e| {
            let haystack = [&e.title, &e.username, &e.url]
                .into_iter()
                .chain(e.tags.iter())
                .chain(e.group_path.iter())
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("\n")
                .to_lowercase();
            terms.iter().all(|t| haystack.contains(t.as_str()))
        })
        .collect())
}

fn collect(group: GroupRef<'_>, recycle_bin: Option<GroupId>, out: &mut Vec<EntrySummary>) {
    for entry in group.entries() {
        out.push(entries::summary(&entry));
    }
    for child in group.groups() {
        if Some(child.id()) != recycle_bin {
            collect(child, recycle_bin, out);
        }
    }
}

/// All tags in use outside the recycle bin, sorted, without duplicates.
pub(crate) fn tags(vault: &Vault) -> Result<Vec<String>, VaultError> {
    let mut tags: Vec<String> = list(vault, &SearchScope::All, "")?.into_iter().flat_map(|e| e.tags).collect();
    tags.sort();
    tags.dedup();
    Ok(tags)
}
