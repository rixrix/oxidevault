//! The unlocked vault: unlock, preservation state, verified atomic save, lock.
//! Entry and group operations live in the per-area modules and go through `service.rs`.
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use keepass::config::{DatabaseConfig, InnerCipherConfig, KdfConfig};
use keepass::db::{MemoryProtection, Times};
use keepass::error::{DatabaseKeyError, DatabaseOpenError};
use keepass::{Database, DatabaseVersion};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::credentials::KeyParts;
use crate::error::{SaveError, UnlockError, VaultError};
use crate::guard::{self, Preservation, PreservationIssue};
use crate::model::{Credentials, EntryDetail, EntryEdit, EntryId, EntrySummary, LoginEdit, SearchScope};
use crate::{SecretString, entries, kdf_limit, search};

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
    /// Keep the previous file as `<stem>.old.kdbx` when saving over it.
    backup_before_save: bool,
    /// The file was KDBX 4.0 and was raised to 4.1 in memory when it was unlocked.
    opened_as_kdbx40: bool,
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

fn summarize_issues(issues: &[PreservationIssue]) -> String {
    match issues.first() {
        None => "unknown reason".into(),
        Some(first) if issues.len() == 1 => first.to_string(),
        Some(first) => format!("{first} (and {} more)", issues.len() - 1),
    }
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// The `keepass` crate's defaults (KDBX 4, AES-256, GZip, ChaCha20 inner stream, Argon2d) with
/// KeePassXC's Argon2 cost (10 iterations, 64 MiB, 4 lanes): the crate's own default asks for
/// 1 GiB, which is too heavy to unlock on modest machines.
fn new_vault_config() -> DatabaseConfig {
    let mut config = DatabaseConfig::default();
    if let KdfConfig::Argon2 {
        iterations,
        memory,
        parallelism,
        ..
    } = &mut config.kdf_config
    {
        *iterations = 10;
        *memory = 64 * 1024 * 1024;
        *parallelism = 4;
    }
    config
}

fn credentials_error(e: &UnlockError) -> VaultError {
    VaultError::InvalidOperation(e.to_string())
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-2]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
/// All KDBX publication paths encrypt and decrypt the proposed model before touching the destination.
fn verified_bytes(db: &Database, keys: &KeyParts) -> Result<Zeroizing<Vec<u8>>, SaveError> {
    let mut bytes = Zeroizing::new(Vec::new());
    db.save(&mut *bytes, keys.database_key())
        .map_err(|e| SaveError::Serialize(e.to_string()))?;
    let reread = Database::parse(&bytes, keys.database_key()).map_err(|_| SaveError::VerificationFailed)?;
    if &reread != db {
        return Err(SaveError::VerificationFailed);
    }
    Ok(bytes)
}

impl Vault {
    // @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
    /// Create a new, empty KDBX 4 vault at `path`, then open it through the normal unlock path
    /// so the preservation guard runs on it. Never replaces an existing file. Runs key
    /// derivation several times; call off the UI thread.
    ///
    /// Defaults follow KeePassXC: AES-256, GZip, ChaCha20 inner stream, Argon2d, recycle bin
    /// enabled, 10 history items of at most 6 MiB, only passwords memory-protected.
    pub(crate) fn create(path: &Path, credentials: Credentials, name: &str) -> Result<Vault, VaultError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(VaultError::InvalidOperation("Give the vault a name.".into()));
        }
        // Fails before any file is touched if there is neither a password nor a key file.
        let keys = KeyParts::load(credentials.clone()).map_err(|e| credentials_error(&e))?;
        if fs::symlink_metadata(path).is_ok() {
            return Err(VaultError::InvalidOperation(
                "A file already exists at that location. Choose another name or folder.".into(),
            ));
        }

        let now = Times::now();
        let mut db = Database::with_config(new_vault_config());
        db.root_mut().name = "Root".into();
        db.meta.generator = Some("OxideVault".into());
        db.meta.database_name = Some(name.to_string());
        db.meta.database_name_changed = Some(now);
        db.meta.settings_changed = Some(now);
        db.meta.master_key_changed = Some(now);
        db.meta.recyclebin_enabled = Some(true);
        db.meta.history_max_items = Some(10);
        db.meta.history_max_size = Some(6 * 1024 * 1024);
        db.meta.memory_protection = Some(MemoryProtection::default());

        let bytes = verified_bytes(&db, &keys)?;
        crate::save::create_new(
            path,
            &bytes,
            #[cfg(test)]
            None,
        )
        .map_err(|e| match e {
            SaveError::Io(io) if io.kind() == std::io::ErrorKind::AlreadyExists => VaultError::InvalidOperation(
                "A file already exists at that location. Choose another name or folder.".into(),
            ),
            other => other.into(),
        })?;

        let vault = Self::unlock_with(path, credentials).map_err(|e| VaultError::InvalidOperation(e.to_string()))?;
        if !vault.is_writable() {
            return Err(VaultError::InvalidOperation(
                "The new vault was created but can't be saved to. Please report this.".into(),
            ));
        }
        Ok(vault)
    }

    // @see docs/specs/110-kdbx-storage/spec.md [FR-1]
    // @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
    /// True if the vault is read-only only because it is KDBX 3.x, which can be upgraded.
    pub(crate) fn can_upgrade(&self) -> bool {
        matches!(self.db.config.version, DatabaseVersion::KDB3(_)) && !self.is_writable()
    }

    // @see docs/specs/110-kdbx-storage/spec.md [FR-1]
    // @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
    /// Upgrade a KDBX 3.x vault to KDBX 4 in memory. The guard re-compares the file as it is on
    /// disk against what the KDBX 4 writer would produce; if anything but the KDBX 3 binary
    /// pool (see `guard::FORMAT_ONLY`) would be lost, the vault is left exactly as it was.
    /// Only the version and inner stream cipher change: KDF, outer cipher and compression are
    /// kept so the master key keeps its strength and the file stays as fast to open as before.
    pub(crate) fn upgrade_format(&mut self) -> Result<(), VaultError> {
        if !self.can_upgrade() {
            return Err(VaultError::InvalidOperation(
                "This vault can't be upgraded: it isn't KDBX 3.x.".into(),
            ));
        }
        let on_disk = Zeroizing::new(fs::read(&self.path).map_err(SaveError::Io)?);
        if sha256(&on_disk) != self.disk_hash {
            return Err(SaveError::ChangedOnDisk.into());
        }

        let mut upgraded = self.db.clone();
        upgraded.config.version = DatabaseConfig::default().version;
        // KeePassXC always writes ChaCha20 for protected values in KDBX 4 (KDBX 3 used Salsa20).
        upgraded.config.inner_cipher_config = InnerCipherConfig::ChaCha20;
        // The upgrade must only touch the format: the vault model without its config is the same.
        let mut before = self.db.clone();
        before.config = upgraded.config.clone();
        if before != upgraded {
            return Err(VaultError::InvalidOperation(
                "Couldn't upgrade the vault safely.".into(),
            ));
        }

        let keys = &self.keys;
        match guard::check_upgrade(&on_disk, &|| keys.database_key(), &upgraded) {
            Preservation::ReadOnly { issues } => Err(VaultError::InvalidOperation(format!(
                "Upgrading would lose data: {}",
                summarize_issues(&issues)
            ))),
            writable @ Preservation::Writable { .. } => {
                self.db = upgraded;
                self.preservation = writable;
                self.dirty = true;
                Ok(())
            }
        }
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
    /// Swap the master key of a writable vault. Save verifies the result with the new key.
    /// A failure before replacement leaves the old key in effect on disk. A directory sync
    /// error after replacement can leave the new key in effect even when save reports an error.
    pub(crate) fn change_credentials(&mut self, new: Credentials) -> Result<(), VaultError> {
        if !self.is_writable() {
            return Err(VaultError::ReadOnly);
        }
        let keys = KeyParts::load(new).map_err(|e| credentials_error(&e))?;
        self.keys = keys;
        self.db.meta.master_key_changed = Some(Times::now());
        self.dirty = true;
        Ok(())
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
    /// See [`crate::VaultService::verify_credentials`].
    pub(crate) fn verify_credentials(&self, given: Credentials) -> Result<(), UnlockError> {
        // One error for every reason, an unreadable key file included.
        match KeyParts::load(given) {
            Ok(given) if self.keys.matches(&given) => Ok(()),
            _ => Err(UnlockError::WrongPassword),
        }
    }

    /// See [`crate::VaultService::has_password`].
    pub(crate) fn has_password(&self) -> bool {
        self.keys.has_password()
    }

    /// A copy of everything a command can change, to undo a failed batch.
    pub(crate) fn snapshot(&self) -> (Database, bool) {
        (self.db.clone(), self.dirty)
    }

    pub(crate) fn restore(&mut self, snapshot: (Database, bool)) {
        (self.db, self.dirty) = snapshot;
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
    /// Unlock with a password only. See [`Vault::unlock_with`].
    pub fn unlock(path: impl AsRef<Path>, password: SecretString) -> Result<Vault, UnlockError> {
        Self::unlock_with(path, Credentials::password(password))
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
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

        kdf_limit::check(&bytes)?;

        let legacy = matches!(DatabaseVersion::parse(&bytes), Ok(DatabaseVersion::KDB3(_)));
        let mut db = Database::parse(&bytes, keys.database_key()).map_err(|e| match e {
            DatabaseOpenError::Key(DatabaseKeyError::IncorrectKey) if legacy => UnlockError::LegacyUnlockFailed,
            DatabaseOpenError::Key(DatabaseKeyError::IncorrectKey) => UnlockError::WrongPassword,
            DatabaseOpenError::Key(other) => keys.key_file_error(other.to_string()),
            DatabaseOpenError::Io(source) => UnlockError::Io {
                path: path.clone(),
                source,
            },
            DatabaseOpenError::UnsupportedVersion | DatabaseOpenError::VersionParse(_) => {
                UnlockError::UnsupportedFormat(e.to_string())
            }
            _ if legacy => UnlockError::LegacyUnlockFailed,
            other => UnlockError::Corrupt(other.to_string()),
        })?;

        // KeePassXC writes KDBX 4.0 whenever a vault uses no 4.1-only feature, and the `keepass`
        // crate can only write 4.1. A 4.1 file without 4.1 features holds the same data and is
        // read by KeePassXC 2.7 and later, so a 4.0 vault is saved as 4.1 instead of being
        // opened read-only. The guard below still has to prove nothing is lost. If the version
        // can't be raised, the guard reports the vault as read-only.
        let was_kdbx40 = matches!(db.config.version, DatabaseVersion::KDB4(0));
        if matches!(db.config.version, DatabaseVersion::KDB4(_)) && db.upgrade().is_err() {
            db = Database::parse(&bytes, keys.database_key()).map_err(|e| UnlockError::Corrupt(e.to_string()))?;
        }
        let opened_as_kdbx40 = was_kdbx40 && !matches!(db.config.version, DatabaseVersion::KDB4(0));

        let preservation = guard::check(&bytes, &|| keys.database_key(), &db);
        Ok(Vault {
            disk_hash: sha256(&bytes),
            path,
            db,
            keys,
            preservation,
            dirty: false,
            backup_before_save: true,
            opened_as_kdbx40,
            #[cfg(test)]
            fault: None,
        })
    }

    // @see docs/specs/110-kdbx-storage/spec.md [FR-3]
    // @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
    /// Turn the backup of the previous file on or off (on by default).
    pub fn set_backup_before_save(&mut self, on: bool) {
        self.backup_before_save = on;
    }

    /// True if the file was KDBX 4.0 when unlocked: saving writes KDBX 4.1.
    pub fn opened_as_kdbx40(&self) -> bool {
        self.opened_as_kdbx40
    }

    /// True if the vault is in KDBX 3.x format (read-only until upgraded).
    pub(crate) fn is_kdbx3(&self) -> bool {
        matches!(self.db.config.version, DatabaseVersion::KDB3(_))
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

    // @see docs/specs/120-entries/spec.md [FR-1]
    // @see docs/specs/120-entries/design.md [DES-OVR]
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

    // @see docs/specs/120-entries/spec.md [FR-1]
    // @see docs/specs/120-entries/design.md [DES-OVR]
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

    // @see docs/specs/110-kdbx-storage/spec.md [FR-2]
    // @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
    /// Save atomically. Refuses read-only vaults and vaults changed on disk since unlock.
    /// Unless turned off, the file being replaced is first kept as `<stem>.old.kdbx`; if that
    /// fails nothing is saved.
    /// Compare the decrypted output with the in-memory vault before replacing the original.
    /// A failure before rename preserves the original. On Unix, syncing the directory can
    /// still fail after replacement, so inspect the file before retrying.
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

        let bytes = verified_bytes(&self.db, &self.keys)?;
        crate::save::replace_atomically(
            &self.path,
            &bytes,
            self.backup_before_save.then_some(on_disk.as_slice()),
            #[cfg(test)]
            self.fault,
        )?;
        self.disk_hash = sha256(&bytes);
        self.dirty = false;
        Ok(())
    }

    // @see docs/specs/110-kdbx-storage/spec.md [FR-4]
    // @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]
    /// Write the current model with its current credentials, retaining the original save baseline.
    pub(crate) fn save_recovery_copy(&self, target: &Path) -> Result<(), SaveError> {
        if let Preservation::ReadOnly { issues } = &self.preservation {
            return Err(SaveError::ReadOnly(issues.clone()));
        }
        let dir = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = target.file_name().ok_or(SaveError::ReservedDestination)?;
        let target = fs::canonicalize(dir)?.join(name);
        // Backup names belong to the rotating backup writer. Reserve the whole suffix so
        // directory aliases and differently normalized Unicode stems cannot evade that rule.
        let portable_name = name.to_string_lossy().trim_end_matches(['.', ' ']).to_ascii_lowercase();
        if target == self.path || portable_name.ends_with(".old.kdbx") {
            return Err(SaveError::ReservedDestination);
        }
        // An existing alias of the source (including symlinks and hard links) is occupied.
        // Re-check atomically at publication in case the name appears during encryption.
        match fs::symlink_metadata(&target) {
            Ok(_) => return Err(SaveError::DestinationExists),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        let bytes = verified_bytes(&self.db, &self.keys)?;
        crate::save::create_new(
            &target,
            &bytes,
            #[cfg(test)]
            self.fault,
        )
        .map_err(|err| match err {
            SaveError::Io(io) if io.kind() == std::io::ErrorKind::AlreadyExists => SaveError::DestinationExists,
            other => other,
        })
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-4]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
    /// Lock the vault: drop the decrypted database and the master password.
    pub fn lock(self) {
        drop(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::Fault;

    // @see docs/specs/110-kdbx-storage/spec.md [FR-4]
    // @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]
    #[cfg(unix)]
    #[test]
    fn recovery_faults_distinguish_before_and_after_publication() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vault.kdbx");
        let copy = dir.path().join("copy.kdbx");
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx"),
            &path,
        )
        .expect("copy fixture");
        let original = fs::read(&path).expect("source");
        let creds = || Zeroizing::new("ov-fixture-password".into());
        let mut vault = Vault::unlock(&path, creds()).expect("unlock");
        vault
            .update_login(
                vault.entries()[0].id,
                &LoginEdit {
                    title: "Recovered edit".into(),
                    ..LoginEdit::default()
                },
            )
            .expect("edit");
        vault.fault = Some(Fault::BeforeRename);
        assert!(matches!(vault.save_recovery_copy(&copy), Err(SaveError::Io(_))));
        assert_eq!(fs::read_dir(dir.path()).expect("list").count(), 1);
        vault.fault = Some(Fault::AfterCreate);
        assert!(matches!(
            vault.save_recovery_copy(&copy),
            Err(SaveError::CreatedButUnsynced(_))
        ));
        assert!(vault.is_dirty());
        assert!(
            Vault::unlock(&copy, creds())
                .expect("published copy")
                .entries()
                .iter()
                .any(|e| e.title == "Recovered edit")
        );
        assert_eq!(fs::read(&path).expect("source"), original);
        assert!(matches!(
            vault.save_recovery_copy(&copy),
            Err(SaveError::DestinationExists)
        ));
    }

    // @see docs/specs/110-kdbx-storage/spec.md [FR-2]
    // @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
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

    // @see docs/specs/110-kdbx-storage/spec.md [FR-1]
    // @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
    /// The `keepass` crate can't write KDBX 3, so a KDBX 3 file that holds data the KDBX 4
    /// writer would drop can't be built here. The guard only compares the file's inner XML
    /// with what the writer would produce from the model, so the same situation is made by
    /// taking a real KDBX 3.1 file (written by KeePassXC) and removing data from the loaded
    /// model: the file then holds something the upgraded vault no longer has.
    #[test]
    fn upgrading_a_kdbx3_file_that_would_lose_data_is_refused_and_it_stays_kdbx3() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/kdbx31-attachment.kdbx");
        type Loss = fn(&mut Vault);
        let losses: [(&str, Loss); 3] = [
            ("attachment", |v| {
                let id = v.entries()[0].id;
                v.db.entry_mut(id)
                    .expect("entry")
                    .remove_attachment_by_name("notes.txt");
            }),
            ("title", |v| {
                let id = v.entries()[0].id;
                v.db.entry_mut(id).expect("entry").set(
                    keepass::db::fields::TITLE,
                    keepass::db::Value::unprotected("not in the file"),
                );
            }),
            ("entry", |v| {
                let id = v.entries()[0].id;
                v.db.entry_mut(id).expect("entry").remove();
            }),
        ];
        for (what, lose) in losses {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("v3.kdbx");
            fs::copy(&src, &path).expect("copy");
            let original = fs::read(&path).expect("read");
            let mut vault = Vault::unlock(&path, Zeroizing::new("ov-fixture-password".into())).expect("unlock");
            assert!(vault.can_upgrade(), "{what}: a clean KDBX 3 file can be upgraded");
            lose(&mut vault);

            let error = vault.upgrade_format().expect_err(what);
            assert!(
                matches!(&error, VaultError::InvalidOperation(m) if m.contains("lose data") || m.contains("safely")),
                "{what}: {error:?}"
            );
            assert!(!vault.is_writable(), "{what}");
            assert!(vault.can_upgrade(), "{what}: still a KDBX 3 vault");
            assert!(matches!(vault.db.config.version, DatabaseVersion::KDB3(_)), "{what}");
            assert_eq!(
                fs::read(&path).expect("read"),
                original,
                "{what}: the file is untouched"
            );
        }
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
    #[test]
    fn failed_save_after_key_change_keeps_the_old_key_working_and_a_retry_uses_the_new_one() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vault.kdbx");
        fs::copy(&src, &path).expect("copy");
        let original = fs::read(&path).expect("read");

        let mut vault = Vault::unlock(&path, Zeroizing::new("ov-fixture-password".into())).expect("unlock");
        vault
            .change_credentials(Credentials::password(Zeroizing::new("replacement".into())))
            .expect("change");

        vault.fault = Some(Fault::BeforeRename);
        assert!(matches!(vault.save(), Err(SaveError::Io(_))));
        assert_eq!(fs::read(&path).expect("read"), original, "original intact");
        assert!(vault.is_dirty());
        Vault::unlock(&path, Zeroizing::new("ov-fixture-password".into())).expect("old key opens the file");

        vault.fault = None;
        vault.save().expect("retry");
        assert!(Vault::unlock(&path, Zeroizing::new("ov-fixture-password".into())).is_err());
        Vault::unlock(&path, Zeroizing::new("replacement".into())).expect("new key opens the file");
    }
}
