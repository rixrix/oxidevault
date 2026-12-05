//! The unlocked vault: unlock, preservation state, verified atomic save, lock.
//! Entry and group operations live in the per-area modules and go through `service.rs`.
//!
//! @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [FR-6] [FR-7] [FR-8] [FR-9] [DES-API]

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use keepass::Database;
use keepass::error::{DatabaseKeyError, DatabaseOpenError};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::credentials::KeyParts;
use crate::error::{SaveError, UnlockError, VaultError};
use crate::guard::{self, Preservation};
use crate::model::{Credentials, EntryDetail, EntryEdit, EntryId, EntrySummary, LoginEdit, SearchScope};
use crate::{SecretString, entries, search};

/// An unlocked vault. Dropping it (or calling [`Vault::lock`]) wipes the decrypted data and
/// the credentials from memory, as far as the underlying types allow.
pub struct Vault {
    path: PathBuf,
    pub(crate) db: Database,
    keys: KeyParts,
    /// SHA-256 of the file as we last read or wrote it, to detect outside changes.
    disk_hash: [u8; 32],
    preservation: Preservation,
    pub(crate) dirty: bool,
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

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

impl Vault {
    /// Unlock with a password only. See [`Vault::unlock_with`].
    pub fn unlock(path: impl AsRef<Path>, password: SecretString) -> Result<Vault, UnlockError> {
        Self::unlock_with(path, Credentials::password(password))
    }

    /// Unlock a vault. This runs the vault's key derivation twice (once to load, once for the
    /// preservation check), so call it off the UI thread.
    pub fn unlock_with(path: impl AsRef<Path>, credentials: Credentials) -> Result<Vault, UnlockError> {
        let given = path.as_ref();
        let io_err = |source| UnlockError::Io {
            path: given.to_path_buf(),
            source,
        };
        let keys = KeyParts::load(credentials)?;
        // Resolve symlinks so saves replace the real file, not the link.
        let path = fs::canonicalize(given).map_err(io_err)?;
        let bytes = Zeroizing::new(fs::read(&path).map_err(io_err)?);

        let db = Database::parse(&bytes, keys.database_key()).map_err(|e| match e {
            DatabaseOpenError::Key(DatabaseKeyError::IncorrectKey) => UnlockError::WrongPassword,
            DatabaseOpenError::Key(other) => keys.key_file_error(other.to_string()),
            DatabaseOpenError::Io(source) => UnlockError::Io {
                path: path.clone(),
                source,
            },
            DatabaseOpenError::UnsupportedVersion | DatabaseOpenError::VersionParse(_) => {
                UnlockError::UnsupportedFormat(e.to_string())
            }
            other => UnlockError::Corrupt(other.to_string()),
        })?;

        let preservation = guard::check(&bytes, &|| keys.database_key(), &db);
        Ok(Vault {
            disk_hash: sha256(&bytes),
            path,
            db,
            keys,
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
            .unwrap_or_else(|| {
                self.path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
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
        search::list(self, &SearchScope::All, "").unwrap_or_default()
    }

    /// Case-insensitive search over the whole vault. See [`crate::Command::List`].
    pub fn search(&self, query: &str) -> Vec<EntrySummary> {
        search::list(self, &SearchScope::All, query).unwrap_or_default()
    }

    pub fn entry(&self, id: EntryId) -> Option<EntryDetail> {
        entries::detail(self, id)
    }

    /// Update a login's standard fields, leaving everything else alone. The previous version
    /// goes into the entry's history. Returns `false` if nothing changed.
    pub fn update_login(&mut self, id: EntryId, edit: &LoginEdit) -> Result<bool, VaultError> {
        let detail = entries::detail(self, id).ok_or(VaultError::EntryNotFound)?;
        let mut full = EntryEdit::from(&detail);
        full.title = edit.title.clone();
        full.username = edit.username.clone();
        full.password = edit.password.clone();
        full.url = edit.url.clone();
        full.notes = edit.notes.clone();
        entries::update(self, id, &full)
    }

    /// Call after every `track_changes()` edit of entry `id`.
    ///
    /// The `keepass` crate files the previous version at the *front* of the entry's history.
    /// KDBX stores history oldest first, and KeePassXC relies on that: it appends new versions
    /// and trims from the front (`Entry::truncateHistory`), so a newest-first history would
    /// make it drop the newest versions. This moves the new version to the end, keeps at most
    /// the vault's `HistoryMaxItems` newest versions as KeePassXC does, rebuilds the
    /// attachment back-references the reorder invalidates, and marks the vault dirty.
    ///
    /// Not applied: the `HistoryMaxSize` limit (KeePassXC applies it on its next save).
    pub(crate) fn finish_tracked_edit(&mut self, id: EntryId) {
        self.dirty = true;
        let max_items = self.db.meta.history_max_items.filter(|n| *n >= 0).map(|n| n as usize);
        let Some(mut entry) = self.db.entry_mut(id) else { return };
        let Some(history) = entry.history.as_ref() else { return };
        let mut versions = history.get_entries().clone();
        if versions.is_empty() {
            return;
        }
        versions.rotate_left(1); // [new, old0, old1, ..] -> [old0, old1, .., new]
        if let Some(max) = max_items {
            let excess = versions.len().saturating_sub(max);
            versions.drain(..excess);
        }
        // `History::add_entry` always inserts at the front, so add newest first.
        let mut rebuilt = keepass::db::History::default();
        for version in versions.into_iter().rev() {
            rebuilt.add_entry(version);
        }
        entry.history = Some(rebuilt);
        // Rebuilds every attachment back-reference and drops attachments that only trimmed
        // versions used.
        self.db.remove_unused_attachments();
    }

    /// Rebuild the in-memory database from its own serialised form.
    ///
    /// Needed after moving an entry that has history: the `keepass` crate leaves the history
    /// versions pointing at the old group, which only a fresh parse corrects, and without it
    /// the save-time read-back comparison fails. Uses a 1-round KDF in zeroised memory, like
    /// the preservation probe; nothing is written to disk and the vault's own KDF settings are
    /// kept. On failure the database is left as it was.
    pub(crate) fn reparse(&mut self) -> Result<(), VaultError> {
        let fail = |what: &str| VaultError::InvalidOperation(format!("Couldn't apply the change ({what})."));
        let config = self.db.config.clone();
        let mut probe = self.db.clone();
        probe.config.kdf_config = keepass::config::KdfConfig::Aes { rounds: 1 };
        let mut bytes = Zeroizing::new(Vec::new());
        probe
            .save(&mut *bytes, self.keys.database_key())
            .map_err(|_| fail("serialise"))?;
        let mut parsed = Database::parse(&bytes, self.keys.database_key()).map_err(|_| fail("re-read"))?;
        parsed.config = config;
        self.db = parsed;
        Ok(())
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
            .save(&mut *bytes, self.keys.database_key())
            .map_err(|e| SaveError::Serialize(e.to_string()))?;
        let reread = Database::parse(&bytes, self.keys.database_key()).map_err(|_| SaveError::VerificationFailed)?;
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

        let mut vault = Vault::unlock(&path, Zeroizing::new("ov-fixture-password".into())).expect("unlock");
        let id = vault.entries()[0].id;
        let edit = LoginEdit {
            title: "changed".into(),
            ..LoginEdit::default()
        };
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
