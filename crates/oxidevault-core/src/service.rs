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
use crate::model::{
    Credentials, EntryDetail, EntryEdit, EntryId, EntrySummary, GroupId, GroupNode, HistoryItem, SearchScope, TotpCode,
};
use crate::vault::Vault;
use crate::{SecretString, attachments, entries, groups, history, search, totp};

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
            C::Save => {
                v.save()?;
                Outcome::Saved
            }
        })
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
