//! The unlocked vault: browse, search, edit, save, lock.
//!
//! @see docs/specs/vault-first-slice/vault-first-slice.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [FR-6] [FR-7] [FR-8] [FR-9] [DES-API]

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use keepass::db::{EntryId, GroupRef, Value, fields};
use keepass::error::{DatabaseKeyError, DatabaseOpenError};
use keepass::{Database, DatabaseKey};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::SecretString;
use crate::error::{SaveError, UnlockError, VaultError};
use crate::guard::{self, Preservation};

/// Attribute names KeePassXC uses for TOTP and passkeys (shown as badges only in this sprint).
const OTP_FIELDS: &[&str] = &["otp", "TOTP Seed"];
const PASSKEY_FIELD: &str = "KPEX_PASSKEY_PRIVATE_KEY_PEM";
const STANDARD_FIELDS: &[&str] = &[fields::TITLE, fields::USERNAME, fields::PASSWORD, fields::URL, fields::NOTES];

/// An unlocked vault. Dropping it (or calling [`Vault::lock`]) wipes the decrypted data and
/// the master password from memory, as far as the underlying types allow.
pub struct Vault {
    path: PathBuf,
    db: Database,
    password: SecretString,
    /// SHA-256 of the file as we last read or wrote it, to detect outside changes.
    disk_hash: [u8; 32],
    preservation: Preservation,
    dirty: bool,
    #[cfg(test)]
    pub(crate) fault: Option<crate::save::Fault>,
}

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Vault")
            .field("path", &self.path)
            .field("writable", &self.preservation.is_writable())
            .field("dirty", &self.dirty)
            .finish_non_exhaustive()
    }
}

/// One row in the entry list. Contains no secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntrySummary {
    pub id: EntryId,
    pub title: String,
    pub username: String,
    pub url: String,
    /// Group names from the root's child down, e.g. `["Email"]`. Empty for root entries.
    pub group_path: Vec<String>,
    pub tags: Vec<String>,
}

/// Everything shown in the detail view.
#[derive(Clone)]
pub struct EntryDetail {
    pub summary: EntrySummary,
    pub password: SecretString,
    pub notes: String,
    /// Custom field names, with `true` if the field is protected. Values are not exposed here.
    pub custom_fields: Vec<(String, bool)>,
    pub attachments: Vec<String>,
    pub history_len: usize,
    pub has_totp: bool,
    pub has_passkey: bool,
}

impl fmt::Debug for EntryDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EntryDetail")
            .field("summary", &self.summary)
            .field("password", &"[redacted]")
            .field("custom_fields", &self.custom_fields)
            .field("attachments", &self.attachments)
            .finish_non_exhaustive()
    }
}

/// New values for a login's standard fields. Unchanged fields are left alone.
#[derive(Clone, Default)]
pub struct LoginEdit {
    pub title: String,
    pub username: String,
    pub password: SecretString,
    pub url: String,
    pub notes: String,
}

impl fmt::Debug for LoginEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginEdit").field("title", &self.title).finish_non_exhaustive()
    }
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn key(password: &str) -> DatabaseKey {
    DatabaseKey::new().with_password(password)
}

impl Vault {
    /// Unlock a vault with its master password. This runs the vault's key derivation twice
    /// (once to load, once for the preservation check), so call it off the UI thread.
    pub fn unlock(path: impl AsRef<Path>, password: SecretString) -> Result<Vault, UnlockError> {
        let given = path.as_ref();
        let io_err = |source| UnlockError::Io { path: given.to_path_buf(), source };
        // Resolve symlinks so saves replace the real file, not the link.
        let path = fs::canonicalize(given).map_err(io_err)?;
        let bytes = Zeroizing::new(fs::read(&path).map_err(io_err)?);

        let db = Database::parse(&bytes, key(&password)).map_err(|e| match e {
            DatabaseOpenError::Key(DatabaseKeyError::IncorrectKey) => UnlockError::WrongPassword,
            DatabaseOpenError::Io(source) => UnlockError::Io { path: path.clone(), source },
            DatabaseOpenError::UnsupportedVersion | DatabaseOpenError::VersionParse(_) => {
                UnlockError::UnsupportedFormat(e.to_string())
            }
            other => UnlockError::Corrupt(other.to_string()),
        })?;

        let preservation = guard::check(&bytes, &password, &db);
        Ok(Vault {
            disk_hash: sha256(&bytes),
            path,
            db,
            password,
            preservation,
            dirty: false,
            #[cfg(test)]
            fault: None,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn name(&self) -> String {
        self.db
            .meta
            .database_name
            .clone()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
    }

    pub fn preservation(&self) -> &Preservation {
        &self.preservation
    }

    pub fn is_writable(&self) -> bool {
        self.preservation.is_writable()
    }

    /// True if there are edits that haven't been saved.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// All entries outside the recycle bin, in group order.
    pub fn entries(&self) -> Vec<EntrySummary> {
        let recycle_bin = self.db.recycle_bin().map(|g| g.id());
        let mut out = Vec::new();
        collect(self.db.root(), &mut Vec::new(), recycle_bin, &mut out);
        out
    }

    /// Case-insensitive search over title, username, URL, tags and group names.
    /// Every whitespace-separated term must match somewhere. Notes and passwords are not searched.
    pub fn search(&self, query: &str) -> Vec<EntrySummary> {
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if terms.is_empty() {
            return self.entries();
        }
        self.entries()
            .into_iter()
            .filter(|e| {
                let haystack = [&e.title, &e.username, &e.url]
                    .into_iter()
                    .cloned()
                    .chain(e.tags.iter().cloned())
                    .chain(e.group_path.iter().cloned())
                    .collect::<Vec<_>>()
                    .join("\n")
                    .to_lowercase();
                terms.iter().all(|t| haystack.contains(t.as_str()))
            })
            .collect()
    }

    pub fn entry(&self, id: EntryId) -> Option<EntryDetail> {
        let summary = self.entries().into_iter().find(|e| e.id == id)?;
        let entry = self.db.entry(id)?;
        let custom_fields = {
            let mut v: Vec<(String, bool)> = entry
                .fields
                .iter()
                .filter(|(k, _)| !STANDARD_FIELDS.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.is_protected()))
                .collect();
            v.sort();
            v
        };
        let mut attachments: Vec<String> = entry.attachments_named().map(|(name, _)| name.to_string()).collect();
        attachments.sort();
        Some(EntryDetail {
            password: Zeroizing::new(entry.get_password().unwrap_or_default().to_string()),
            notes: entry.get(fields::NOTES).unwrap_or_default().to_string(),
            history_len: entry.history.as_ref().map_or(0, |h| h.get_entries().len()),
            has_totp: OTP_FIELDS.iter().any(|f| entry.fields.contains_key(*f)),
            has_passkey: entry.fields.contains_key(PASSKEY_FIELD),
            custom_fields,
            attachments,
            summary,
        })
    }

    /// Update a login's standard fields. The previous version goes into the entry's history and
    /// its modification time is updated, as KeePassXC does. Returns `false` if nothing changed.
    pub fn update_login(&mut self, id: EntryId, edit: &LoginEdit) -> Result<bool, VaultError> {
        let entry = self.db.entry(id).ok_or(VaultError::EntryNotFound)?;
        let current = |name: &str| entry.get(name).unwrap_or_default().to_string();
        let wanted: [(&str, &str); 5] = [
            (fields::TITLE, &edit.title),
            (fields::USERNAME, &edit.username),
            (fields::PASSWORD, &edit.password),
            (fields::URL, &edit.url),
            (fields::NOTES, &edit.notes),
        ];
        let changes: Vec<(&str, &str, bool)> = wanted
            .into_iter()
            .filter(|(name, value)| current(name).as_str() != *value)
            .map(|(name, value)| {
                // Keep each field's existing protection; passwords are always protected.
                let protect =
                    name == fields::PASSWORD || entry.fields.get(name).is_some_and(|v| v.is_protected());
                (name, value, protect)
            })
            .collect();
        if changes.is_empty() {
            return Ok(false);
        }

        let mut entry = self.db.entry_mut(id).ok_or(VaultError::EntryNotFound)?;
        entry.track_changes().edit(|e| {
            for (name, value, protect) in &changes {
                let value = if *protect { Value::protected(*value) } else { Value::unprotected(*value) };
                e.set(*name, value);
            }
        });
        self.dirty = true;
        Ok(true)
    }

    /// Save atomically. Refuses read-only vaults and vaults changed on disk since unlock.
    /// The encrypted output is decrypted and compared to the in-memory vault before it replaces
    /// the original; on any failure the original file is untouched.
    pub fn save(&mut self) -> Result<(), SaveError> {
        if let Preservation::ReadOnly { issues } = &self.preservation {
            return Err(SaveError::ReadOnly(issues.clone()));
        }
        let on_disk = fs::read(&self.path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => SaveError::Missing(self.path.clone()),
            _ => SaveError::Io(e),
        })?;
        if sha256(&on_disk) != self.disk_hash {
            return Err(SaveError::ChangedOnDisk);
        }

        let mut bytes = Zeroizing::new(Vec::new());
        self.db
            .save(&mut *bytes, key(&self.password))
            .map_err(|e| SaveError::Serialize(e.to_string()))?;
        let reread = Database::parse(&bytes, key(&self.password)).map_err(|_| SaveError::VerificationFailed)?;
        if reread != self.db {
            return Err(SaveError::VerificationFailed);
        }

        crate::save::replace_atomically(
            &self.path,
            &bytes,
            #[cfg(test)]
            self.fault,
        )?;
        self.disk_hash = sha256(&bytes);
        self.dirty = false;
        Ok(())
    }

    /// Lock the vault: drop the decrypted database and the master password.
    pub fn lock(self) {
        drop(self);
    }
}

fn collect(
    group: GroupRef<'_>,
    path: &mut Vec<String>,
    recycle_bin: Option<keepass::db::GroupId>,
    out: &mut Vec<EntrySummary>,
) {
    for entry in group.entries() {
        out.push(EntrySummary {
            id: entry.id(),
            title: entry.get_title().unwrap_or_default().to_string(),
            username: entry.get_username().unwrap_or_default().to_string(),
            url: entry.get_url().unwrap_or_default().to_string(),
            group_path: path.clone(),
            tags: entry.tags.clone(),
        });
    }
    for child in group.groups() {
        if Some(child.id()) == recycle_bin {
            continue;
        }
        path.push(child.name.clone());
        collect(child, path, recycle_bin, out);
        path.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::Fault;

    #[test]
    fn fault_before_rename_leaves_original_intact_and_cleans_up() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vault.kdbx");
        fs::copy(&src, &path).expect("copy");
        let original = fs::read(&path).expect("read");

        let mut vault =
            Vault::unlock(&path, Zeroizing::new("ov-fixture-password".into())).expect("unlock");
        let id = vault.entries()[0].id;
        let edit = LoginEdit { title: "changed".into(), ..LoginEdit::default() };
        vault.update_login(id, &edit).expect("edit");

        vault.fault = Some(Fault::BeforeRename);
        assert!(matches!(vault.save(), Err(SaveError::Io(_))));
        assert_eq!(fs::read(&path).expect("read"), original, "original intact");
        assert_eq!(fs::read_dir(dir.path()).expect("ls").count(), 1, "temp file removed");

        // Retrying without the fault succeeds: the in-memory edit and disk hash are still valid.
        vault.fault = None;
        vault.save().expect("retry");
        assert_ne!(fs::read(&path).expect("read"), original);
    }
}
