//! Moving data in and out of a vault: applying an import plan, and the plaintext CSV export.
//!
//! Applying a plan is all-or-nothing and in memory only: it changes the vault the same way
//! other edits do (dirty until `Save`, which goes through the preservation guard and the
//! atomic save path). The CSV export writes only to the path the caller chose.
//! @see docs/specs/140-import-export/spec.md [FR-2]
//! @see docs/specs/140-import-export/design.md [DES-APPLY]

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::path::Path;

use keepass::db::Icon;

use crate::entries;
use crate::error::VaultError;
use crate::groups;
use crate::import::{ImportPlan, MAX_ITEMS, clean_group_path};
use crate::model::{GroupId, SearchScope};
use crate::search;
use crate::totp;
use crate::vault::Vault;

/// Finds or creates the groups an import needs, remembering what it found.
struct GroupIndex {
    base: GroupId,
    bin: Option<GroupId>,
    by_path: HashMap<Vec<String>, GroupId>,
    children: HashMap<GroupId, HashMap<String, GroupId>>,
}

impl GroupIndex {
    fn new(vault: &Vault, base: GroupId) -> Self {
        Self {
            base,
            bin: vault.db.recycle_bin().map(|b| b.id()),
            by_path: HashMap::new(),
            children: HashMap::new(),
        }
    }

    // @see docs/specs/140-import-export/spec.md [FR-2]
    // @see docs/specs/140-import-export/design.md [DES-APPLY]
    /// The group at `path` below the base group, created if missing. An existing group is
    /// reused by name; the recycle bin never is.
    fn resolve(&mut self, vault: &mut Vault, path: &[String]) -> Result<GroupId, VaultError> {
        let Some((name, parent_path)) = path.split_last() else {
            return Ok(self.base);
        };
        if let Some(id) = self.by_path.get(path) {
            return Ok(*id);
        }
        let parent = self.resolve(vault, parent_path)?;
        if !self.children.contains_key(&parent) {
            let mut named = HashMap::new();
            if let Some(group) = vault.db.group(parent) {
                for child in group.groups().filter(|c| Some(c.id()) != self.bin) {
                    named.entry(child.name.clone()).or_insert(child.id());
                }
            }
            self.children.insert(parent, named);
        }
        let existing = self.children.get(&parent).and_then(|c| c.get(name)).copied();
        let id = match existing {
            Some(id) => id,
            None => {
                let id = groups::create(vault, parent, name)?;
                self.children.entry(parent).or_default().insert(name.clone(), id);
                id
            }
        };
        self.by_path.insert(path.to_vec(), id);
        Ok(id)
    }
}

// @see docs/specs/140-import-export/spec.md [FR-2]
// @see docs/specs/140-import-export/design.md [DES-APPLY]
/// Apply `plan` below `into`. On any error the vault, including its dirty flag, is put back
/// exactly as it was.
pub(crate) fn apply(vault: &mut Vault, plan: &ImportPlan, into: GroupId) -> Result<usize, VaultError> {
    if vault.db.group(into).is_none() {
        return Err(VaultError::GroupNotFound);
    }
    if groups::in_recycle_bin(vault, into) {
        return Err(VaultError::InvalidOperation(
            "Choose a group outside the recycle bin to import into.".into(),
        ));
    }
    if plan.entries.len() > MAX_ITEMS || plan.groups.len() > MAX_ITEMS {
        return Err(VaultError::InvalidOperation(
            "This import has too many items (the limit is 100,000).".into(),
        ));
    }
    if plan.is_empty() {
        return Ok(0);
    }
    let snapshot = vault.snapshot();
    let mut index = GroupIndex::new(vault, into);
    let result = (|| {
        for path in &plan.groups {
            index.resolve(vault, &clean_group_path(path))?;
        }
        for entry in &plan.entries {
            let path = clean_group_path(&entry.group_path);
            let group = index.resolve(vault, &path)?;
            let id = entries::create_full(
                vault,
                group,
                &entry.edit,
                entry.totp.as_deref().map(String::as_str),
                &entry.attachments,
            )?;
            let mut created = vault.db.entry_mut(id).ok_or(VaultError::EntryNotFound)?;
            let metadata = &entry.csv_metadata;
            if let Some(icon) = metadata.icon {
                created.set_icon_builtin(icon);
            }
            if let Some(time) = metadata.created {
                created.times.creation = Some(time);
            }
            if let Some(time) = metadata.modified {
                created.times.last_modification = Some(time);
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(plan.entries.len()),
        Err(e) => {
            vault.restore(snapshot);
            Err(e)
        }
    }
}

const CSV_HEADER: [&str; 10] = [
    "Group",
    "Title",
    "Username",
    "Password",
    "URL",
    "Notes",
    "TOTP",
    "Icon",
    "Last Modified",
    "Created",
];

fn iso(time: Option<chrono::NaiveDateTime>) -> String {
    time.map(|t| format!("{}Z", t.to_string().replace(' ', "T")))
        .unwrap_or_default()
}

fn write_failed(e: &std::io::Error) -> VaultError {
    VaultError::InvalidOperation(format!("Couldn't write the file ({}).", e.kind()))
}

// @see docs/specs/140-import-export/spec.md [FR-4]
// @see docs/specs/140-import-export/design.md [DES-CSV]
/// Write every entry outside the recycle bin as KeePassXC-style CSV. The file is created new
/// (an existing path, including a symlink, is refused) and readable by the owner only; a
/// partly written file is removed. Custom fields and attachments have no column and are left
/// out.
pub(crate) fn export_csv(vault: &Vault, path: &Path) -> Result<usize, VaultError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => {
            VaultError::InvalidOperation("A file already exists at that location. Choose another name.".into())
        }
        _ => write_failed(&e),
    })?;
    match write_rows(vault, file) {
        Ok(count) => Ok(count),
        Err(e) => {
            // The file was created above, so it is ours to remove; nothing else is touched.
            let _ = fs::remove_file(path);
            Err(e)
        }
    }
}

// @see docs/specs/140-import-export/spec.md [FR-4]
// @see docs/specs/140-import-export/design.md [DES-CSV]
fn write_rows(vault: &Vault, file: fs::File) -> Result<usize, VaultError> {
    let root = vault.db.root().name.clone();
    let mut writer = csv::WriterBuilder::new()
        .quote_style(csv::QuoteStyle::Always)
        .from_writer(file);
    writer.write_record(CSV_HEADER).map_err(|e| write_failed(&e.into()))?;
    let summaries = search::list(vault, &SearchScope::All, "")?;
    for summary in &summaries {
        let detail = entries::detail(vault, summary.id).ok_or(VaultError::EntryNotFound)?;
        let entry = vault.db.entry(summary.id).ok_or(VaultError::EntryNotFound)?;
        let icon = match entry.icon() {
            Some(Icon::BuiltIn(id)) => *id,
            _ => 0,
        };
        let group = std::iter::once(root.as_str())
            .chain(summary.group_path.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join("/");
        let otp = totp::export_url(vault, summary.id);
        writer
            .write_record([
                group.as_str(),
                summary.title.as_str(),
                summary.username.as_str(),
                detail.password.as_str(),
                summary.url.as_str(),
                detail.notes.as_str(),
                otp.as_deref().map_or("", String::as_str),
                icon.to_string().as_str(),
                iso(entry.times.last_modification).as_str(),
                iso(entry.times.creation).as_str(),
            ])
            .map_err(|e| write_failed(&e.into()))?;
    }
    let file = writer.into_inner().map_err(|e| write_failed(&e.into_error()))?;
    file.sync_all().map_err(|e| write_failed(&e))?;
    Ok(summaries.len())
}
