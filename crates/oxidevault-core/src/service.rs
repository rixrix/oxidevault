//! The single entry point for vault operations. The UI, and later the CLI and browser bridge,
//! send [`Command`]s and get [`Outcome`]s; nothing else reaches the vault.
//!
//! Write commands change the vault in memory and mark it dirty. Only [`Command::Save`] touches
//! disk, through the preservation guard and atomic save.
//!
//! This file only dispatches. Behaviour lives in the per-area modules.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-13] [DES-API]

use std::fmt;
use std::path::Path;

use keepass::Database;

use crate::error::{SaveError, UnlockError, VaultError};
use crate::guard::Preservation;
use crate::health::HealthScan;
use crate::import::ImportPlan;
use crate::model::{
    AccessCandidate, AccessFieldError, AccessFieldValue, AccessRevision, AccessRevisionError, Credentials, EntryDetail,
    EntryEdit, EntryId, EntrySummary, GroupId, GroupNode, HistoryItem, SearchScope, Timestamp, TotpCode,
};
use crate::settings::{self, VaultSettings, VaultWarning};
use crate::vault::Vault;
use crate::{SecretString, attachments, entries, groups, history, revision, search, totp, transfer};

pub enum Command {
    // ---- read ----
    Tree,
    List {
        scope: SearchScope,
        query: String,
    },
    Entry(EntryId),
    Tags,
    History(EntryId),
    HistoryVersion {
        id: EntryId,
        index: usize,
    },
    Totp {
        id: EntryId,
        at_unix: u64,
    },
    ReadAttachment {
        id: EntryId,
        name: String,
    },
    // ---- write (in memory; nothing reaches disk until Save) ----
    CreateEntry {
        group: GroupId,
        edit: EntryEdit,
    },
    UpdateEntry {
        id: EntryId,
        edit: EntryEdit,
    },
    DuplicateEntry(EntryId),
    MoveEntry {
        id: EntryId,
        to: GroupId,
    },
    /// Recycle, or delete permanently if already in the bin or the bin is disabled.
    DeleteEntry(EntryId),
    /// Move an entry out of the recycle bin, back to its previous group if that still exists.
    RestoreEntry(EntryId),
    RestoreHistory {
        id: EntryId,
        index: usize,
    },
    SetTotp {
        id: EntryId,
        otpauth_or_secret: SecretString,
    },
    RemoveTotp(EntryId),
    AddAttachment {
        id: EntryId,
        name: String,
        data: Vec<u8>,
    },
    RemoveAttachment {
        id: EntryId,
        name: String,
    },
    CreateGroup {
        parent: GroupId,
        name: String,
    },
    RenameGroup {
        id: GroupId,
        name: String,
    },
    MoveGroup {
        id: GroupId,
        to: GroupId,
    },
    DeleteGroup(GroupId),
    EmptyRecycleBin,
    /// Create an entry together with its TOTP and attachments as one change: all of it, or
    /// nothing. `totp` is an `otpauth://` URL or a bare secret.
    CreateEntryFull {
        group: GroupId,
        edit: EntryEdit,
        totp: Option<SecretString>,
        attachments: Vec<(String, Vec<u8>)>,
    },
    /// Run several write commands as one change: all of them apply, or none do.
    /// May not contain `Save` or another `Batch`.
    Batch(Vec<Command>),
    Save,
}

impl Command {
    /// Variant name only; safe to log.
    pub fn name(&self) -> &'static str {
        use Command::{
            AddAttachment, CreateEntry, CreateGroup, DeleteEntry, DeleteGroup, DuplicateEntry, EmptyRecycleBin, Entry,
            History, HistoryVersion, List, MoveEntry, MoveGroup, ReadAttachment, RemoveAttachment, RemoveTotp,
            RenameGroup, RestoreEntry, RestoreHistory, Save, SetTotp, Tags, Totp, Tree, UpdateEntry,
        };
        match self {
            Tree => "Tree",
            List { .. } => "List",
            Entry(_) => "Entry",
            Tags => "Tags",
            History(_) => "History",
            HistoryVersion { .. } => "HistoryVersion",
            Totp { .. } => "Totp",
            ReadAttachment { .. } => "ReadAttachment",
            CreateEntry { .. } => "CreateEntry",
            UpdateEntry { .. } => "UpdateEntry",
            DuplicateEntry(_) => "DuplicateEntry",
            MoveEntry { .. } => "MoveEntry",
            DeleteEntry(_) => "DeleteEntry",
            RestoreEntry(_) => "RestoreEntry",
            RestoreHistory { .. } => "RestoreHistory",
            SetTotp { .. } => "SetTotp",
            RemoveTotp(_) => "RemoveTotp",
            AddAttachment { .. } => "AddAttachment",
            RemoveAttachment { .. } => "RemoveAttachment",
            CreateGroup { .. } => "CreateGroup",
            RenameGroup { .. } => "RenameGroup",
            MoveGroup { .. } => "MoveGroup",
            DeleteGroup(_) => "DeleteGroup",
            EmptyRecycleBin => "EmptyRecycleBin",
            Command::CreateEntryFull { .. } => "CreateEntryFull",
            Command::Batch(_) => "Batch",
            Save => "Save",
        }
    }

    pub fn is_write(&self) -> bool {
        use Command::{Entry, History, HistoryVersion, List, ReadAttachment, Tags, Totp, Tree};
        !matches!(
            self,
            Tree | List { .. }
                | Entry(_)
                | Tags
                | History(_)
                | HistoryVersion { .. }
                | Totp { .. }
                | ReadAttachment { .. }
        )
    }
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Command::{}", self.name())
    }
}

pub enum Outcome {
    Tree(GroupNode),
    Entries(Vec<EntrySummary>),
    Entry(Box<EntryDetail>),
    Tags(Vec<String>),
    History(Vec<HistoryItem>),
    Totp(TotpCode),
    Bytes(Vec<u8>),
    Created(EntryId),
    GroupCreated(GroupId),
    /// A write succeeded. `false` means it was a no-op (nothing differed).
    Changed(bool),
    /// One outcome per command of a `Batch`, in order.
    Batch(Vec<Outcome>),
    Saved,
}

impl fmt::Debug for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Outcome::Tree(_) => "Tree",
            Outcome::Entries(_) => "Entries",
            Outcome::Entry(_) => "Entry",
            Outcome::Tags(_) => "Tags",
            Outcome::History(_) => "History",
            Outcome::Totp(_) => "Totp",
            Outcome::Bytes(_) => "Bytes",
            Outcome::Created(_) => "Created",
            Outcome::GroupCreated(_) => "GroupCreated",
            Outcome::Changed(_) => "Changed",
            Outcome::Batch(_) => "Batch",
            Outcome::Saved => "Saved",
        };
        write!(f, "Outcome::{name}")
    }
}

/// An unlocked vault behind the command interface.
#[derive(Debug)]
pub struct VaultService {
    vault: Vault,
    /// The one saved state [`VaultService::restore_checkpoint`] returns to: the database and
    /// dirty flag. At most one is held, so memory stays at one extra copy of the vault.
    checkpoint: Option<(Database, bool)>,
}

impl VaultService {
    /// Unlock a vault. Runs slow key derivation; call off the UI thread.
    pub fn unlock(path: &Path, credentials: Credentials) -> Result<Self, UnlockError> {
        Ok(Self {
            vault: Vault::unlock_with(path, credentials)?,
            checkpoint: None,
        })
    }

    pub fn execute(&mut self, command: Command) -> Result<Outcome, VaultError> {
        let v = &mut self.vault;
        if command.is_write() && !v.is_writable() {
            return Err(VaultError::ReadOnly);
        }
        use Command as C;
        Ok(match command {
            C::Tree => Outcome::Tree(groups::tree(v)?),
            C::List { scope, query } => Outcome::Entries(search::list(v, &scope, &query)?),
            C::Entry(id) => Outcome::Entry(Box::new(entries::detail(v, id).ok_or(VaultError::EntryNotFound)?)),
            C::Tags => Outcome::Tags(search::tags(v)?),
            C::History(id) => Outcome::History(history::list(v, id)?),
            C::HistoryVersion { id, index } => Outcome::Entry(Box::new(history::version(v, id, index)?)),
            C::Totp { id, at_unix } => Outcome::Totp(totp::code(v, id, at_unix)?),
            C::ReadAttachment { id, name } => Outcome::Bytes(attachments::read(v, id, &name)?),

            C::CreateEntry { group, edit } => Outcome::Created(entries::create(v, group, &edit)?),
            C::UpdateEntry { id, edit } => Outcome::Changed(entries::update(v, id, &edit)?),
            C::DuplicateEntry(id) => Outcome::Created(entries::duplicate(v, id)?),
            C::MoveEntry { id, to } => Outcome::Changed(entries::move_to(v, id, to)?),
            C::DeleteEntry(id) => Outcome::Changed(entries::delete(v, id)?),
            C::RestoreEntry(id) => Outcome::Changed(entries::restore(v, id)?),
            C::RestoreHistory { id, index } => Outcome::Changed(history::restore(v, id, index)?),
            C::SetTotp { id, otpauth_or_secret } => Outcome::Changed(totp::set(v, id, &otpauth_or_secret)?),
            C::RemoveTotp(id) => Outcome::Changed(totp::remove(v, id)?),
            C::AddAttachment { id, name, data } => Outcome::Changed(attachments::add(v, id, &name, data)?),
            C::RemoveAttachment { id, name } => Outcome::Changed(attachments::remove(v, id, &name)?),
            C::CreateGroup { parent, name } => Outcome::GroupCreated(groups::create(v, parent, &name)?),
            C::RenameGroup { id, name } => Outcome::Changed(groups::rename(v, id, &name)?),
            C::MoveGroup { id, to } => Outcome::Changed(groups::move_to(v, id, to)?),
            C::DeleteGroup(id) => Outcome::Changed(groups::delete(v, id)?),
            C::EmptyRecycleBin => Outcome::Changed(groups::empty_recycle_bin(v)?),
            C::CreateEntryFull {
                group,
                edit,
                totp,
                attachments,
            } => Outcome::Created(entries::create_full(
                v,
                group,
                &edit,
                totp.as_deref().map(String::as_str),
                &attachments,
            )?),
            C::Batch(commands) => return self.execute_batch(commands),
            C::Save => {
                v.save()?;
                // The saved state is the new baseline; the old snapshot is no longer a way back.
                self.checkpoint = None;
                Outcome::Saved
            }
        })
    }

    /// All-or-nothing: validate first, then run in order, and on the first error put back the
    /// exact database and dirty flag from before the batch.
    ///
    /// The snapshot is a full clone of the in-memory vault, taken once per batch (an editor's
    /// Done, not per keystroke). The caller's `Session` counts the batch as one write.
    fn execute_batch(&mut self, commands: Vec<Command>) -> Result<Outcome, VaultError> {
        if let Some(bad) = commands.iter().find(|c| matches!(c, Command::Save | Command::Batch(_))) {
            return Err(VaultError::InvalidOperation(format!(
                "A batch can't contain {}.",
                bad.name()
            )));
        }
        let snapshot = self.vault.snapshot();
        let mut outcomes = Vec::with_capacity(commands.len());
        for command in commands {
            match self.execute(command) {
                Ok(outcome) => outcomes.push(outcome),
                Err(e) => {
                    self.vault.restore(snapshot);
                    return Err(e);
                }
            }
        }
        Ok(Outcome::Batch(outcomes))
    }

    pub fn name(&self) -> String {
        self.vault.name()
    }

    pub fn path(&self) -> &Path {
        self.vault.path()
    }

    pub fn preservation(&self) -> &Preservation {
        self.vault.preservation()
    }

    /// Write the current vault to a fresh encrypted KDBX file after a save conflict.
    /// The session still targets the original file and keeps its dirty state and undo checkpoint.
    ///
    /// # Errors
    /// Refuses read-only vaults, reserved paths, occupied names and failed verification or I/O.
    /// A directory sync error after publication reports that the new file was created.
    pub fn save_recovery_copy(&self, path: &Path) -> Result<(), SaveError> {
        self.vault.save_recovery_copy(path)
    }

    /// Prepare password health analysis without modifying the vault.
    pub fn health_scan(&self, as_of: crate::Timestamp) -> HealthScan {
        HealthScan::new(&self.vault, as_of)
    }

    /// Create a new, empty KDBX 4 vault at `path` and open it. Refuses to overwrite an existing
    /// file. Runs key derivation; call off the UI thread.
    pub fn create(path: &Path, credentials: Credentials, name: &str) -> Result<Self, VaultError> {
        Ok(Self {
            vault: Vault::create(path, credentials, name)?,
            checkpoint: None,
        })
    }

    /// True if this vault is read-only only because of its file format (KDBX 3.x) and
    /// [`VaultService::upgrade_format`] can make it writable.
    pub fn can_upgrade(&self) -> bool {
        self.vault.can_upgrade()
    }

    /// Upgrade a KDBX 3.x vault to KDBX 4 in memory and make it writable if nothing would be
    /// lost. Nothing is written until `Save`. Runs key derivation; call off the UI thread.
    pub fn upgrade_format(&mut self) -> Result<(), VaultError> {
        // The format and writability change; a snapshot of the old state would not restore them.
        self.checkpoint = None;
        self.vault.upgrade_format()
    }

    /// Replace the master password and/or key file. Takes effect at the next `Save`; until
    /// then the file on disk still opens with the old credentials.
    pub fn change_credentials(&mut self, new: Credentials) -> Result<(), VaultError> {
        // Credentials are not part of the snapshot, so restoring would leave them out of step.
        self.checkpoint = None;
        self.vault.change_credentials(new)
    }

    /// Check that the person at the keyboard knows this open vault's master key, in constant
    /// time and without key derivation.
    ///
    /// The vault's current credentials count. After [`VaultService::change_credentials`] those
    /// are the new ones, also before a `Save`, because the next `Save` encrypts with them. The
    /// old ones are refused then, although the file on disk still opens with them.
    ///
    /// Reads the given key file and nothing else. The vault file is not read, so a change to it
    /// by another program cannot refuse the right credentials. Nothing is written and the vault
    /// does not change. Call off the UI thread, because the key file can be on a slow disk.
    ///
    /// # Errors
    /// Always [`UnlockError::WrongPassword`]: for a wrong, missing or extra password or key
    /// file, and for a key file that cannot be read. It does not say which part was wrong.
    ///
    /// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-33] [DES-DESKTOP]
    pub fn verify_credentials(&self, credentials: Credentials) -> Result<(), UnlockError> {
        self.vault.verify_credentials(credentials)
    }

    /// Whether the open vault's current credentials include a password that is not empty. Without
    /// one the key file alone opens the vault, so a screen that asks for the credentials must not
    /// offer the key file by itself. It says nothing else about the credentials.
    ///
    /// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-33] [DES-DESKTOP]
    pub fn has_password(&self) -> bool {
        self.vault.has_password()
    }

    /// Apply an import plan under the group `into`: creates missing groups, then the entries.
    /// All of it applies or none of it. Returns the number of entries created. In memory only.
    ///
    /// Takes a checkpoint first (replacing any earlier one), so the import can be undone
    /// exactly with [`VaultService::restore_checkpoint`]. If the import fails, the earlier
    /// checkpoint is kept.
    pub fn import(&mut self, plan: &ImportPlan, into: GroupId) -> Result<usize, VaultError> {
        if !self.vault.is_writable() {
            return Err(VaultError::ReadOnly);
        }
        let earlier = self.checkpoint.replace(self.vault.snapshot());
        let result = transfer::apply(&mut self.vault, plan, into);
        if result.is_err() {
            self.checkpoint = earlier;
        }
        result
    }

    /// Remember the database and dirty flag as they are now, replacing any earlier checkpoint.
    /// This is one full copy of the vault in memory until it is restored or a `Save` succeeds.
    pub fn checkpoint(&mut self) {
        self.checkpoint = Some(self.vault.snapshot());
    }

    /// True if [`VaultService::restore_checkpoint`] has something to go back to.
    pub fn has_checkpoint(&self) -> bool {
        self.checkpoint.is_some()
    }

    /// Put the vault back exactly as it was at the checkpoint (database and dirty flag), then
    /// drop the checkpoint. An error if there is none.
    pub fn restore_checkpoint(&mut self) -> Result<(), VaultError> {
        let snapshot = self
            .checkpoint
            .take()
            .ok_or_else(|| VaultError::InvalidOperation("There is nothing to go back to.".into()))?;
        self.vault.restore(snapshot);
        Ok(())
    }

    /// Write the vault's entries as plaintext KeePassXC-style CSV to `path`, which must not
    /// exist. Returns the number of entries written. The caller warns the user first.
    pub fn export_csv(&self, path: &Path) -> Result<usize, VaultError> {
        transfer::export_csv(&self.vault, path)
    }

    /// The vault's current settings.
    pub fn settings(&self) -> VaultSettings {
        settings::read(&self.vault)
    }

    /// Change the vault's settings. Returns `false` if nothing differed. Takes effect at Save.
    pub fn set_settings(&mut self, settings: &VaultSettings) -> Result<bool, VaultError> {
        if !self.vault.is_writable() {
            return Err(VaultError::ReadOnly);
        }
        settings::apply(&mut self.vault, settings)
    }

    /// Keep the previous file as `<stem>.old.kdbx` when saving over it (on by default). An app
    /// preference: it is not stored in the vault.
    pub fn set_backup_before_save(&mut self, on: bool) {
        self.vault.set_backup_before_save(on);
    }

    /// Weaknesses in this vault's format and key derivation.
    pub fn warnings(&self) -> Vec<VaultWarning> {
        settings::vault_warnings(self.vault.is_kdbx3(), &settings::read(&self.vault).kdf)
    }

    /// List active, unexpired entries' IDs, titles and URLs at the supplied UTC time.
    ///
    /// @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [NFR-3] [DES-ARCH]
    pub fn access_candidates(&self, at: Timestamp) -> Vec<AccessCandidate> {
        entries::access_candidates(&self.vault, at)
    }

    /// List selectable current field names without reading their values.
    ///
    /// # Errors
    /// Returns the reason if the entry is missing, recycled or expired.
    pub fn access_field_names(&self, id: EntryId, at: Timestamp) -> Result<Vec<String>, AccessFieldError> {
        entries::access_field_names(&self.vault, id, at)
    }

    /// Check whether one current field may be selected, without reading its value.
    ///
    /// # Errors
    /// Returns the entry or field's reason for being unavailable.
    pub fn check_access_field(&self, id: EntryId, name: &str, at: Timestamp) -> Result<(), AccessFieldError> {
        entries::check_access_field(&self.vault, id, name, at)
    }

    /// Count bytes for the desktop consent summary without copying the selected value.
    ///
    /// # Errors
    /// Returns the entry or field's reason for being unavailable at the supplied UTC time.
    pub fn access_field_len(&self, id: EntryId, name: &str, at: Timestamp) -> Result<usize, AccessFieldError> {
        entries::access_field_len(&self.vault, id, name, at)
    }

    /// Recheck eligibility and copy only the selected current field into a zeroizing value.
    ///
    /// # Errors
    /// Returns the entry or field's reason for being unavailable at the supplied UTC time.
    pub fn read_access_field(
        &self,
        id: EntryId,
        name: &str,
        at: Timestamp,
    ) -> Result<AccessFieldValue, AccessFieldError> {
        entries::read_access_field(&self.vault, id, name, at)
    }

    /// Compute a salted digest of the entry's current content, to compare with one taken when
    /// a timed approval was given. Any move of the entry or of a containing group, recycle,
    /// restore, or edit of a field, tag, attachment, time or other setting gives a different
    /// revision. History versions are not covered. Reads only; the vault is not changed.
    ///
    /// The revision derives from vault content alone, so an unchanged entry gives an equal
    /// revision after a save, a lock and a reopen. Revisions are comparable only under the
    /// same salt; pass a fresh random salt for each approval and keep both in memory.
    ///
    /// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-2] [DES-SEC]
    ///
    /// # Errors
    /// Returns [`AccessRevisionError::SaltTooShort`] for a salt shorter than
    /// [`AccessRevision::MIN_SALT_LEN`], and [`AccessRevisionError::Entry`] with the same reason
    /// [`VaultService::check_access_field`] gives if the entry is missing, recycled or expired
    /// at the supplied UTC time. Either error ends the approval.
    pub fn access_entry_revision(
        &self,
        id: EntryId,
        salt: &[u8],
        at: Timestamp,
    ) -> Result<AccessRevision, AccessRevisionError> {
        revision::access_entry_revision(&self.vault, id, salt, at)
    }

    /// True if the file was KDBX 4.0 when unlocked, so saving writes KDBX 4.1.
    pub fn opened_as_kdbx40(&self) -> bool {
        self.vault.opened_as_kdbx40()
    }

    /// True if deleting moves items to the recycle bin; false if a delete is permanent.
    pub fn recycle_bin_enabled(&self) -> bool {
        groups::bin_enabled(&self.vault)
    }

    pub fn is_writable(&self) -> bool {
        self.vault.is_writable()
    }

    pub fn is_dirty(&self) -> bool {
        self.vault.is_dirty()
    }

    /// Lock: drop the decrypted vault and the credentials.
    pub fn lock(self) {
        self.vault.lock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::ImportPlan;
    use crate::model::EntryEdit;

    /// The strongest form of "exactly as before": the whole in-memory database is equal.
    #[test]
    fn failed_batch_restores_the_database_model_and_dirty_flag() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
        let dir = tempfile::tempdir().expect("tempdir");
        let copy = dir.path().join("v.kdbx");
        std::fs::copy(path, &copy).expect("copy");
        let mut service = VaultService::unlock(
            &copy,
            Credentials::password(SecretString::new("ov-fixture-password".into())),
        )
        .expect("unlock");
        let id = service.vault.entries()[0].id;
        let root = service.vault.db.root().id();
        let before = service.vault.db.clone();

        let edit = EntryEdit {
            title: "changed".into(),
            ..EntryEdit::default()
        };
        let result = service.execute(Command::Batch(vec![
            Command::UpdateEntry { id, edit },
            Command::DeleteEntry(id),
            Command::CreateGroup {
                parent: root,
                name: "g".into(),
            },
            Command::MoveEntry { id, to: GroupId::new() },
        ]));
        assert!(result.is_err());
        assert!(service.vault.db == before, "database model differs after rollback");
        assert!(!service.vault.is_dirty());
    }

    fn open_copy(dir: &Path) -> VaultService {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
        let copy = dir.join("v.kdbx");
        std::fs::copy(path, &copy).expect("copy");
        VaultService::unlock(
            &copy,
            Credentials::password(SecretString::new("ov-fixture-password".into())),
        )
        .expect("unlock")
    }

    fn sample_plan() -> ImportPlan {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/imports/bitwarden-sample.json");
        crate::import::read_export(&path, crate::import::ImportFormat::BitwardenJson, None).expect("read export")
    }

    #[test]
    fn restore_after_import_gives_an_equal_model_and_the_old_dirty_flag() {
        for dirty_first in [false, true] {
            let dir = tempfile::tempdir().expect("tempdir");
            let mut service = open_copy(dir.path());
            let root = service.vault.db.root().id();
            if dirty_first {
                service
                    .execute(Command::CreateGroup {
                        parent: root,
                        name: "unsaved".into(),
                    })
                    .expect("create group");
            }
            let before = service.vault.db.clone();
            assert_eq!(service.is_dirty(), dirty_first);

            service.import(&sample_plan(), root).expect("import");
            assert!(service.vault.db != before && service.is_dirty());
            assert!(service.has_checkpoint());

            service.restore_checkpoint().expect("restore");
            assert!(service.vault.db == before, "database model differs after restore");
            assert_eq!(service.is_dirty(), dirty_first);
            assert!(!service.has_checkpoint());
        }
    }
}
