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

use crate::error::{UnlockError, VaultError};
use crate::guard::Preservation;
use crate::import::ImportPlan;
use crate::model::{
    Credentials, EntryDetail, EntryEdit, EntryId, EntrySummary, GroupId, GroupNode, HistoryItem, SearchScope, TotpCode,
};
use crate::settings::{self, VaultSettings};
use crate::vault::Vault;
use crate::{SecretString, attachments, entries, groups, history, search, totp, transfer};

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
}

impl VaultService {
    /// Unlock a vault. Runs slow key derivation; call off the UI thread.
    pub fn unlock(path: &Path, credentials: Credentials) -> Result<Self, UnlockError> {
        Ok(Self {
            vault: Vault::unlock_with(path, credentials)?,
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

    /// Create a new, empty KDBX 4 vault at `path` and open it. Refuses to overwrite an existing
    /// file. Runs key derivation; call off the UI thread.
    pub fn create(path: &Path, credentials: Credentials, name: &str) -> Result<Self, VaultError> {
        Ok(Self {
            vault: Vault::create(path, credentials, name)?,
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
        self.vault.upgrade_format()
    }

    /// Replace the master password and/or key file. Takes effect at the next `Save`; until
    /// then the file on disk still opens with the old credentials.
    pub fn change_credentials(&mut self, new: Credentials) -> Result<(), VaultError> {
        self.vault.change_credentials(new)
    }

    /// Apply an import plan under the group `into`: creates missing groups, then the entries.
    /// All of it applies or none of it. Returns the number of entries created. In memory only.
    pub fn import(&mut self, plan: &ImportPlan, into: GroupId) -> Result<usize, VaultError> {
        if !self.vault.is_writable() {
            return Err(VaultError::ReadOnly);
        }
        transfer::apply(&mut self.vault, plan, into)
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
}
