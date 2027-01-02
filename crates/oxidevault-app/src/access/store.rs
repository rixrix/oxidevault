//! Owner-private, bounded journal for pair digests, bindings and delivery receipts.
//! Each complete, synced line is a versioned state transaction. Compaction replaces the
//! file atomically. Raw pair credentials and vault fields never belong in this store.
// @see docs/specs/300-local-access/spec.md [FR-5] [NFR-1]
// @see docs/specs/300-local-access/design.md [DES-STORE]
// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{FileExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use oxidevault_access::history::{AdminKind, AdminRecord, BindingTarget, GrantKind, GrantRecord, PairTarget};
use oxidevault_access::protocol::{PairingUse, Role};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::BindingPurpose;

const MAX_LINE: usize = 512 * 1024;
const ROTATE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pair {
    pub id: String,
    pub role: Role,
    #[serde(default)]
    pub label: String,
    digest: [u8; 32],
    /// UTC creation time. Absent for a pair stored before the time was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    /// The label the client chose for itself at pairing. Absent for a pair stored before
    /// labels existed and for a client that sent none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    // @see docs/specs/300-local-access/spec.md [FR-2]
    // @see docs/specs/300-local-access/design.md [DES-PAIR]
    /// Who works through this pairing, as the person confirmed it. Absent for a pair stored
    /// before the use existed, which counts as a person's and is shown as not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing_use: Option<PairingUse>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    pub id: String,
    pub vault_path: PathBuf,
    pub vault_root: String,
    pub project: PathBuf,
    /// Absent for the default template, and for every binding stored before
    /// environments existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    pub alias: String,
    pub purpose: BindingPurpose,
    pub entry: String,
    pub field: String,
    pub destination: Option<(u64, u64)>,
}

impl Binding {
    /// Vault, project, environment, alias and purpose kind identify one binding.
    pub(super) fn same_identity(&self, other: &Self) -> bool {
        self.vault_path == other.vault_path
            && self.vault_root == other.vault_root
            && self.project == other.project
            && self.environment == other.environment
            && self.alias == other.alias
            && self.purpose.same_kind(&other.purpose)
    }

    fn target(&self) -> BindingTarget {
        BindingTarget {
            binding: self.id.clone(),
            project: self.project.to_string_lossy().into_owned(),
            environment: self.environment.clone(),
            alias: self.alias.clone(),
        }
    }
}

/// A project folder and environment the user added for one vault. It keeps a project
/// with no binding known across a restart.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Project {
    pub vault_path: PathBuf,
    pub vault_root: String,
    pub project: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
}

// @see docs/specs/320-approvals/spec.md [FR-6]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
/// The entry and field that answer Git for one host of one vault. It belongs to no project.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GitHost {
    pub id: String,
    pub vault_path: PathBuf,
    pub vault_root: String,
    /// Lower case, with `:port` only when a port was named. `host` and `host:443` differ.
    pub host: String,
    pub entry: String,
    pub field: String,
}

/// Git hosts kept over all vaults.
const MAX_GIT_HOSTS: usize = 128;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    vault: String,
    id: String,
    peer: String,
    operation: String,
    binding_ids: Vec<String>,
    utc: String,
    outcome: String,
    receipt: Option<String>,
    /// Environment of a run. The name is not a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    environment: Option<String>,
    /// Present for an administrative action, which has no request behind it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    admin: Option<AdminRecord>,
    /// Present for a record about an approval for a limited time: created, used or ended.
    /// It names the grant and never holds what the grant covers beyond the contract's members.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grant: Option<GrantRecord>,
    /// A release made under a grant, with no prompt. Such records have their own history
    /// budget, so a busy grant cannot push pairings, approvals and changes out of history.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    granted: bool,
}

/// Completed history records kept, apart from the uses of grants.
const KEPT_RECORDS: usize = 500;
/// Completed records of grant uses kept: each use writes its release and its count.
const KEPT_GRANT_USES: usize = 200;

impl Event {
    fn completed(&self) -> bool {
        self.outcome != "intent"
    }

    /// The release or the count of one use of a grant.
    fn grant_use(&self) -> bool {
        self.granted || matches!(self.grant, Some(GrantRecord::GrantUsed { .. }))
    }
}

/// Drop the oldest completed records over each budget. An unresolved intent always stays.
fn trim(events: &mut Vec<Event>) {
    for (uses, kept) in [(true, KEPT_GRANT_USES), (false, KEPT_RECORDS)] {
        let class = |e: &Event| e.completed() && e.grant_use() == uses;
        let mut over = events.iter().filter(|e| class(e)).count().saturating_sub(kept);
        events.retain(|e| {
            if over > 0 && class(e) {
                over -= 1;
                false
            } else {
                true
            }
        });
    }
}

/// Caller name stored for an action taken in the desktop itself.
const DESKTOP: &str = "desktop";
/// Outcome of an administrative record. It is written with the change, so it is complete.
const DONE: &str = "done";

fn admin_event(vault: &str, record: AdminRecord) -> Event {
    Event {
        vault: vault.into(),
        id: super::random_id(),
        peer: DESKTOP.into(),
        operation: record.kind().as_str().into(),
        binding_ids: vec![],
        utc: jiff::Timestamp::now().to_string(),
        outcome: DONE.into(),
        receipt: None,
        environment: None,
        admin: Some(record),
        grant: None,
        granted: false,
    }
}

/// A Git host was added or removed on the desktop. The shared administrative records name a
/// project and an alias, which a Git host has not, so these two are named by operation. The
/// record holds the binding's identifier and never its host.
const GIT_BIND: &str = "git_bind";
const GIT_UNBIND: &str = "git_unbind";

fn git_host_event(vault: &str, operation: &str, binding: &str) -> Event {
    Event {
        vault: vault.into(),
        id: super::random_id(),
        peer: DESKTOP.into(),
        operation: operation.into(),
        binding_ids: vec![binding.into()],
        utc: jiff::Timestamp::now().to_string(),
        outcome: DONE.into(),
        receipt: None,
        environment: None,
        admin: None,
        grant: None,
        granted: false,
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    version: u8,
    pub pairs: Vec<Pair>,
    pub bindings: Vec<Binding>,
    events: Vec<Event>,
    #[serde(default)]
    pub projects: Vec<Project>,
    /// Left out while there is none, so a journal without Git hosts keeps its stored form.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub git_hosts: Vec<GitHost>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 1,
            pairs: vec![],
            bindings: vec![],
            events: vec![],
            projects: vec![],
            git_hosts: vec![],
        }
    }
}

pub(super) struct Store {
    pub vault: String,
    path: PathBuf,
    pub state: State,
    writable: bool,
    /// Held for the store's lifetime. Every commit rewrites the whole state, so a second
    /// writer could restore a revoked pair or drop a binding.
    lock: File,
    #[cfg(test)]
    pub(super) interrupt: Option<WriteStage>,
    /// Writes that still succeed before `interrupt` takes effect.
    #[cfg(test)]
    pub(super) interrupt_after: usize,
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq)]
pub(super) enum WriteStage {
    Compacted,
    Appended,
    Synced,
    ClearMarker,
}

fn open_log(path: &Path, create: bool) -> io::Result<File> {
    let file = OpenOptions::new()
        .append(true)
        .read(true)
        .create(create)
        .mode(0o600)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)?;
    let m = file.metadata()?;
    if !m.is_file()
        || m.nlink() != 1
        || m.uid() != nix::unistd::geteuid().as_raw()
        || m.permissions().mode() & 0o777 != 0o600
        || m.len() > ROTATE_BYTES + MAX_LINE as u64 + 1
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}

impl Store {
    /// Read the last committed policy under a shared lock. A busy or damaged store cannot
    /// provide a hint. Opening the vault for ordinary use must not create or recover policy.
    pub(super) fn has_paired_clients(root: &Path) -> io::Result<bool> {
        let open = |name: &str, max: u64| {
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
                .open(root.join(name))?;
            let meta = file.metadata()?;
            if !meta.is_file()
                || meta.nlink() != 1
                || meta.uid() != nix::unistd::geteuid().as_raw()
                || meta.permissions().mode() & 0o777 != 0o600
                || meta.len() > max
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok::<_, io::Error>(file)
        };
        let lock = open("policy.lock", 8)?;
        lock.try_lock_shared().map_err(io::Error::from)?;
        let file = open("policy.log", ROTATE_BYTES + MAX_LINE as u64 + 1)?;
        let size = file.metadata()?.len();
        let committed = match lock.metadata()?.len() {
            0 => size,
            8 => {
                let mut bytes = [0; 8];
                lock.read_exact_at(&mut bytes, 0)?;
                u64::from_le_bytes(bytes)
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        };
        if committed > size {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut reader = BufReader::new(std::io::Read::take(file, committed));
        let mut line = Vec::new();
        let mut paired = false;
        loop {
            line.clear();
            let n = reader.read_until(b'\n', &mut line)?;
            if n == 0 {
                break;
            }
            if line.last() != Some(&b'\n') || n > MAX_LINE + 1 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let state: State = serde_json::from_slice(&line).map_err(|_| io::ErrorKind::InvalidData)?;
            if state.version != 1 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            paired = !state.pairs.is_empty();
        }
        Ok(paired)
    }

    pub(super) fn open(root: &Path) -> io::Result<Self> {
        let path = root.join("policy.log");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
            .open(root.join("policy.lock"))?;
        let meta = lock.metadata()?;
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.uid() != nix::unistd::geteuid().as_raw()
            || meta.permissions().mode() & 0o777 != 0o600
            || !matches!(meta.len(), 0 | 8)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        lock.try_lock().map_err(io::Error::from)?;
        let mut state = State::default();
        if let Ok(meta) = path.symlink_metadata()
            && (!meta.is_file()
                || meta.permissions().mode() & 0o077 != 0
                || meta.len() > ROTATE_BYTES + MAX_LINE as u64 + 1)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let file = open_log(&path, true)?;
        // A nonempty marker names the last committed byte. Even a complete JSON line may
        // have been written by an update that subsequently failed to sync or commit.
        if lock.metadata()?.len() != 0 {
            let mut bytes = [0; 8];
            lock.read_exact_at(&mut bytes, 0)?;
            let committed = u64::from_le_bytes(bytes);
            if committed > file.metadata()?.len() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            if committed > 0 {
                let mut last = [0; 1];
                file.read_exact_at(&mut last, committed - 1)?;
                if last[0] != b'\n' {
                    return Err(io::ErrorKind::InvalidData.into());
                }
            }
            file.set_len(committed)?;
            file.sync_all()?;
            lock.set_len(0)?;
            lock.sync_all()?;
        }
        let mut read = BufReader::new(&file);
        let mut good = 0;
        let mut line = Vec::new();
        loop {
            line.clear();
            let n = read.read_until(b'\n', &mut line)?;
            if n == 0 {
                break;
            }
            if line.len() > MAX_LINE + 1 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            if line.last() != Some(&b'\n') {
                // A process died before committing the final line. Never reuse its intent.
                file.set_len(good)?;
                file.sync_all()?;
                break;
            }
            state = serde_json::from_slice(&line).map_err(|_| io::ErrorKind::InvalidData)?;
            if state.version != 1 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            good += n as u64;
        }
        File::open(root)?.sync_all()?;
        let mut store = Self {
            vault: String::new(),
            path,
            state,
            writable: true,
            lock,
            #[cfg(test)]
            interrupt: None,
            #[cfg(test)]
            interrupt_after: 0,
        };
        if store.state.events.iter().any(|e| e.outcome == "intent") {
            store.update(|s| {
                for e in &mut s.events {
                    if e.outcome == "intent" {
                        e.outcome = "unknown".into();
                    }
                }
            })?;
        }
        Ok(store)
    }

    // @see docs/specs/300-local-access/spec.md [FR-5] [NFR-1]
    // @see docs/specs/300-local-access/design.md [DES-STORE]
    fn update(&mut self, update: impl FnOnce(&mut State)) -> io::Result<()> {
        if !self.writable {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut next = self.state.clone();
        update(&mut next);
        trim(&mut next.events);
        let mut frame = serde_json::to_vec(&next).map_err(|_| io::ErrorKind::InvalidData)?;
        if frame.len() > MAX_LINE {
            return Err(io::ErrorKind::InvalidData.into());
        }
        frame.push(b'\n');
        self.writable = false;
        let mut file = open_log(&self.path, false)?;
        if file.metadata()?.len() + frame.len() as u64 > ROTATE_BYTES {
            // Rotate the already committed state first. Either directory entry describes
            // exactly the same policy if the directory sync or the following update fails.
            let parent = self.path.parent().ok_or(io::ErrorKind::InvalidInput)?;
            let directory = File::open(parent)?;
            let mut temp = tempfile::NamedTempFile::new_in(parent)?;
            serde_json::to_writer(&mut temp, &self.state)?;
            temp.write_all(b"\n")?;
            temp.as_file().sync_all()?;
            temp.persist(&self.path)?;
            #[cfg(test)]
            self.fail_at(WriteStage::Compacted)?;
            directory.sync_all()?;
            file = open_log(&self.path, false)?;
        }
        let committed = file.metadata()?.len();
        self.lock.write_all_at(&committed.to_le_bytes(), 0)?;
        self.lock.sync_all()?;
        let append = (|| -> io::Result<()> {
            file.write_all(&frame)?;
            #[cfg(test)]
            self.fail_at(WriteStage::Appended)?;
            file.sync_all()?;
            #[cfg(test)]
            self.fail_at(WriteStage::Synced)?;
            Ok(())
        })();
        if let Err(error) = append {
            // Remove the failed record immediately when possible. The durable marker
            // stays in place so a later opener also rolls back an interrupted cleanup.
            file.set_len(committed)?;
            file.sync_all()?;
            return Err(error);
        }
        let commit = self.lock.set_len(0).and_then(|()| self.lock.sync_all());
        #[cfg(test)]
        let commit = commit.and_then(|()| self.fail_at(WriteStage::ClearMarker));
        if let Err(error) = commit {
            // Clearing the rollback marker had an uncertain outcome. Restore the log
            // before returning an error. A surviving marker also restores it on reopen.
            // Re-arm recovery as well as rolling back now; either durable operation
            // suffices if the device cannot complete the other one.
            let marker = self
                .lock
                .write_all_at(&committed.to_le_bytes(), 0)
                .and_then(|()| self.lock.sync_all());
            let rollback = file.set_len(committed).and_then(|()| file.sync_all());
            marker.or(rollback)?;
            return Err(error);
        }
        self.state = next;
        self.writable = true;
        Ok(())
    }

    #[cfg(test)]
    fn fail_at(&mut self, stage: WriteStage) -> io::Result<()> {
        if self.interrupt == Some(stage) {
            if self.interrupt_after > 0 {
                self.interrupt_after -= 1;
                return Ok(());
            }
            self.interrupt = None;
            return Err(io::Error::other("simulated journal failure"));
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn add_pair(&mut self, role: Role, label: &str, token: &str) -> io::Result<String> {
        self.add_labelled_pair(role, label, None, None, token)
    }

    /// Store a pair. `client` is the label the client sent with `pair_begin`, already
    /// checked with the shared label rule. It is absent when the client sent none.
    pub(super) fn add_labelled_pair(
        &mut self,
        role: Role,
        label: &str,
        client: Option<&str>,
        pairing_use: Option<PairingUse>,
        token: &str,
    ) -> io::Result<String> {
        if client.is_some_and(|client| !oxidevault_access::template::valid_client_label(client)) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if self.state.pairs.len() >= 32 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let id = super::random_id();
        let pair = Pair {
            id: id.clone(),
            role,
            digest: Sha256::digest(token.as_bytes()).into(),
            label: label.into(),
            created: Some(jiff::Timestamp::now().to_string()),
            client: client.map(str::to_owned),
            pairing_use,
        };
        // The record names the pair by identifier and role. The label stays in the pair.
        let record = admin_event(&self.vault, AdminRecord::Pair(PairTarget { pair: id.clone(), role }));
        self.update(|s| {
            s.pairs.push(pair);
            s.events.push(record);
        })?;
        Ok(id)
    }

    /// Change who works through a terminal pair. Only the desktop's own action calls this.
    ///
    /// # Errors
    /// The identifier is not a terminal pair, or the journal cannot be written.
    pub(super) fn set_pairing_use(&mut self, id: &str, pairing_use: PairingUse) -> io::Result<()> {
        let terminal = |pair: &Pair| pair.id == id && pair.role == Role::Terminal;
        if !self.state.pairs.iter().any(terminal) {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.update(|s| {
            if let Some(pair) = s.pairs.iter_mut().find(|pair| terminal(pair)) {
                pair.pairing_use = Some(pairing_use);
            }
        })
    }

    pub(super) fn writable(&self) -> bool {
        self.writable
    }

    // @see docs/specs/300-local-access/spec.md [FR-2]
    // @see docs/specs/300-local-access/design.md [DES-PAIR]
    pub(super) fn authenticate(&self, role: Role, token: &str) -> Option<String> {
        let digest: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        self.state
            .pairs
            .iter()
            .find(|p| {
                // Compare every byte so timing does not reveal a matching prefix.
                let diff = p.digest.iter().zip(&digest).fold(0u8, |acc, (a, b)| acc | (a ^ b));
                p.role == role && diff == 0
            })
            .map(|p| p.id.clone())
    }

    /// Store a binding. A binding with the same identity is replaced, and history records
    /// its removal and the new binding in the same commit.
    pub(super) fn bind(&mut self, b: Binding) -> io::Result<()> {
        let replaced: Vec<_> = self
            .state
            .bindings
            .iter()
            .filter(|old| old.id == b.id || old.same_identity(&b))
            .map(Binding::target)
            .collect();
        if self.state.bindings.len() >= 512 && replaced.is_empty() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut records: Vec<_> = replaced
            .into_iter()
            .map(|target| admin_event(&self.vault, AdminRecord::Unbind(target)))
            .collect();
        records.push(admin_event(&self.vault, AdminRecord::Bind(b.target())));
        self.update(|s| {
            s.bindings.retain(|old| old.id != b.id && !old.same_identity(&b));
            s.bindings.push(b);
            s.events.extend(records);
        })
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-4]
    // @see docs/specs/310-project-bindings/design.md [DES-COPY]
    /// Save the complete copy and its redacted outcome in one journal frame.
    pub(super) fn worktree_result(
        &mut self,
        pair: &str,
        environment: Option<String>,
        outcome: &str,
        copies: Vec<Binding>,
    ) -> io::Result<()> {
        if (outcome == "approved") == copies.is_empty()
            || self.state.bindings.len() + copies.len() > 512
            || copies.iter().enumerate().any(|(i, b)| {
                self.state
                    .bindings
                    .iter()
                    .chain(&copies[..i])
                    .any(|old| old.id == b.id || old.same_identity(b))
            })
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let event = Event {
            vault: self.vault.clone(),
            id: super::random_id(),
            peer: pair.into(),
            operation: "worktree".into(),
            binding_ids: copies.iter().map(|b| b.id.clone()).collect(),
            utc: jiff::Timestamp::now().to_string(),
            outcome: outcome.into(),
            receipt: None,
            environment,
            admin: None,
            grant: None,
            granted: false,
        };
        self.update(|state| {
            for b in copies {
                state
                    .events
                    .push(admin_event(&event.vault, AdminRecord::Bind(b.target())));
                state.bindings.push(b);
            }
            state.events.push(event);
        })
    }

    /// Pin the provider identifiers learned on a workflow binding's first lookup. This is
    /// not an administrative action, so it writes no history record.
    pub(super) fn pin_destination(&mut self, id: &str, destination: (u64, u64)) -> io::Result<()> {
        if !self.state.bindings.iter().any(|b| b.id == id) {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.update(|s| {
            if let Some(binding) = s.bindings.iter_mut().find(|b| b.id == id) {
                binding.destination = Some(destination);
            }
        })
    }

    /// Remove one pair or one binding, with its `revoke` or `unbind` record in the same commit.
    pub(super) fn revoke(&mut self, id: &str) -> io::Result<AdminKind> {
        let record = if let Some(pair) = self.state.pairs.iter().find(|p| p.id == id) {
            AdminRecord::Revoke(PairTarget {
                pair: pair.id.clone(),
                role: pair.role,
            })
        } else if let Some(binding) = self.state.bindings.iter().find(|b| b.id == id) {
            AdminRecord::Unbind(binding.target())
        } else {
            return Err(io::ErrorKind::NotFound.into());
        };
        let kind = record.kind();
        let event = admin_event(&self.vault, record);
        self.update(|s| {
            s.bindings.retain(|b| b.id != id);
            s.pairs.retain(|p| p.id != id);
            s.events.push(event);
        })?;
        Ok(kind)
    }

    /// Record enabling or disabling, which changes no other stored state.
    pub(super) fn admin(&mut self, record: AdminRecord) -> io::Result<()> {
        let event = admin_event(&self.vault, record);
        self.update(|s| s.events.push(event))
    }

    pub(super) fn add_project(&mut self, project: Project) -> io::Result<()> {
        if self.state.projects.contains(&project) {
            return Ok(());
        }
        if self.state.projects.len() >= 128 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.update(|s| s.projects.push(project))
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-3]
    // @see docs/specs/310-project-bindings/design.md [DES-BIND]
    /// Forget a project and remove its bindings, each with an `unbind` record, in one commit.
    /// A project with a binding stays known, so the bindings cannot outlive it.
    pub(super) fn remove_project(&mut self, project: &Project) -> io::Result<()> {
        let inside = |b: &Binding| {
            b.vault_path == project.vault_path
                && b.vault_root == project.vault_root
                && b.project == project.project
                && b.environment == project.environment
        };
        let records: Vec<_> = self
            .state
            .bindings
            .iter()
            .filter(|b| inside(b))
            .map(|b| admin_event(&self.vault, AdminRecord::Unbind(b.target())))
            .collect();
        self.update(|s| {
            s.projects.retain(|p| p != project);
            s.bindings.retain(|b| !inside(b));
            s.events.extend(records);
        })
    }

    /// Whether this vault already has a credential for exactly this host and port.
    pub(super) fn git_host_taken(&self, vault_path: &Path, vault_root: &str, host: &str) -> bool {
        self.state
            .git_hosts
            .iter()
            .any(|old| old.vault_path == vault_path && old.vault_root == vault_root && old.host == host)
    }

    /// Store a Git host with its record in one commit. An existing one is never replaced.
    ///
    /// # Errors
    /// The vault has a credential for this host, the limit is reached, the host is not in its
    /// stored form, or the journal cannot be written.
    pub(super) fn bind_git_host(&mut self, git: GitHost) -> io::Result<()> {
        if super::git::canonical_host(&git.host).as_ref() != Some(&git.host) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if self.git_host_taken(&git.vault_path, &git.vault_root, &git.host) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if self.state.git_hosts.len() >= MAX_GIT_HOSTS {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let record = git_host_event(&self.vault, GIT_BIND, &git.id);
        self.update(|s| {
            s.git_hosts.push(git);
            s.events.push(record);
        })
    }

    /// Remove one Git host with its record in one commit.
    ///
    /// # Errors
    /// The identifier is not a Git host, or the journal cannot be written.
    pub(super) fn remove_git_host(&mut self, id: &str) -> io::Result<()> {
        if !self.state.git_hosts.iter().any(|old| old.id == id) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let record = git_host_event(&self.vault, GIT_UNBIND, id);
        self.update(|s| {
            s.git_hosts.retain(|old| old.id != id);
            s.events.push(record);
        })
    }

    // @see docs/specs/300-local-access/spec.md [FR-5] [NFR-1]
    // @see docs/specs/300-local-access/design.md [DES-STORE]
    pub(super) fn intent(
        &mut self,
        peer: &str,
        operation: &str,
        binding_ids: Vec<String>,
        environment: Option<String>,
    ) -> io::Result<String> {
        self.begin(peer, operation, binding_ids, environment, false)
    }

    /// The intent of a release made under a grant. See [`Event::granted`].
    pub(super) fn granted_intent(
        &mut self,
        peer: &str,
        binding_ids: Vec<String>,
        environment: Option<String>,
    ) -> io::Result<String> {
        self.begin(peer, "launch", binding_ids, environment, true)
    }

    fn begin(
        &mut self,
        peer: &str,
        operation: &str,
        binding_ids: Vec<String>,
        environment: Option<String>,
        granted: bool,
    ) -> io::Result<String> {
        let id = super::random_id();
        let event = Event {
            vault: self.vault.clone(),
            id: id.clone(),
            peer: peer.into(),
            operation: operation.into(),
            binding_ids,
            utc: jiff::Timestamp::now().to_string(),
            outcome: "intent".into(),
            receipt: None,
            environment,
            admin: None,
            grant: None,
            granted,
        };
        self.update(|s| s.events.push(event))?;
        Ok(id)
    }

    /// Record that a grant was created, used or ended. `caller` is the pair the grant
    /// belongs to. The record is complete when written.
    pub(super) fn grant(&mut self, caller: &str, record: GrantRecord) -> io::Result<()> {
        let environment = match &record {
            GrantRecord::GrantCreated(created) => created.environment.clone(),
            _ => None,
        };
        let event = Event {
            vault: self.vault.clone(),
            id: super::random_id(),
            peer: caller.into(),
            operation: record.kind().as_str().into(),
            binding_ids: vec![],
            utc: jiff::Timestamp::now().to_string(),
            outcome: DONE.into(),
            receipt: None,
            environment,
            admin: None,
            grant: Some(record),
            granted: false,
        };
        self.update(|s| s.events.push(event))
    }

    // @see docs/specs/300-local-access/spec.md [FR-5] [NFR-1]
    // @see docs/specs/300-local-access/design.md [DES-STORE]
    pub(super) fn finish(&mut self, id: &str, outcome: &str, receipt: Option<&str>) -> io::Result<()> {
        if !self.state.events.iter().any(|e| e.id == id) {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.update(|s| {
            if let Some(event) = s.events.iter_mut().find(|e| e.id == id) {
                event.outcome = outcome.into();
                if let Some(receipt) = receipt {
                    event.receipt = Some(receipt.into());
                }
            }
        })
    }

    fn short(id: &str) -> String {
        id.chars().take(8).collect()
    }

    /// Resolve a pair's label when the row is read. History stores only the identifier.
    fn pair_name(&self, id: &str, role: Option<Role>) -> String {
        match (self.state.pairs.iter().find(|p| p.id == id), role) {
            (Some(pair), _) => format!("{} ({:?} · {})", pair.label, pair.role, Self::short(id)),
            (None, Some(role)) => format!("Removed client ({role:?} · {})", Self::short(id)),
            (None, None) => format!("Removed client ({})", Self::short(id)),
        }
    }

    fn row(&self, e: &Event) -> HistoryRow {
        if let Some(record) = &e.grant {
            let scope = match record {
                GrantRecord::GrantCreated(created) => format!(
                    "{} · {} · {} s · {} uses{}",
                    created.grant,
                    created.project,
                    created.lifetime_secs,
                    created.use_limit,
                    if created.after_lock {
                        " · keeps working after lock"
                    } else {
                        ""
                    }
                ),
                GrantRecord::GrantUsed { grant, used } => format!("{grant} · use {used}"),
                GrantRecord::GrantEnded { grant, reason } => format!("{grant} · {}", reason.as_str()),
            };
            return HistoryRow {
                time: e.utc.clone(),
                operation: HistoryOperation::Grant(record.kind()),
                caller: self.pair_name(&e.peer, None),
                project: match record {
                    GrantRecord::GrantCreated(created) => Some(PathBuf::from(&created.project)),
                    _ => None,
                },
                client: Some(e.peer.clone()),
                scope,
                environment: e.environment.clone(),
                outcome: HistoryOutcome::read(&e.outcome),
                receipt: None,
            };
        }
        // What the project and client filters match: the folder a row is about and the pair
        // that asked or was changed. Neither is drawn.
        let (project, client) = match &e.admin {
            Some(
                AdminRecord::Pair(t)
                | AdminRecord::Revoke(t)
                | AdminRecord::ClientPaused(t)
                | AdminRecord::ClientResumed(t),
            ) => (None, Some(t.pair.clone())),
            Some(AdminRecord::Bind(t) | AdminRecord::Unbind(t)) => (Some(PathBuf::from(&t.project)), None),
            Some(AdminRecord::Enable {} | AdminRecord::Disable {}) => (None, None),
            None => (
                e.binding_ids
                    .iter()
                    .find_map(|id| self.state.bindings.iter().find(|b| &b.id == id))
                    .map(|b| b.project.clone()),
                (!matches!(e.operation.as_str(), "pair" | GIT_BIND | GIT_UNBIND)).then(|| e.peer.clone()),
            ),
        };
        let (operation, caller, scope, environment) = match &e.admin {
            Some(record) => {
                let (scope, environment) = match record {
                    AdminRecord::Enable {} | AdminRecord::Disable {} => ("This vault".to_owned(), None),
                    AdminRecord::Pair(t)
                    | AdminRecord::Revoke(t)
                    | AdminRecord::ClientPaused(t)
                    | AdminRecord::ClientResumed(t) => (self.pair_name(&t.pair, Some(t.role)), None),
                    AdminRecord::Bind(t) | AdminRecord::Unbind(t) => {
                        (format!("{} · {}", t.alias, t.project), t.environment.clone())
                    }
                };
                (
                    HistoryOperation::Admin(record.kind()),
                    "Desktop".to_owned(),
                    scope,
                    environment,
                )
            }
            None => {
                let operation = match e.operation.as_str() {
                    "launch" => HistoryOperation::Run,
                    "workflow" => HistoryOperation::WorkflowStatus,
                    "scan" => HistoryOperation::Scan,
                    "worktree" => HistoryOperation::Worktree,
                    "fill" => HistoryOperation::Fill,
                    "pair" => HistoryOperation::PairRequest,
                    "git_credential" => HistoryOperation::GitCredential,
                    GIT_BIND => HistoryOperation::GitHostAdded,
                    GIT_UNBIND => HistoryOperation::GitHostRemoved,
                    _ => HistoryOperation::Other,
                };
                let scope = match operation {
                    HistoryOperation::Fill => "One website".to_owned(),
                    HistoryOperation::Scan => "Project files".to_owned(),
                    HistoryOperation::Worktree => "Worktree bindings".to_owned(),
                    HistoryOperation::PairRequest => "New client".to_owned(),
                    // Resolved while the host is still bound. The record itself holds no host.
                    HistoryOperation::GitCredential
                    | HistoryOperation::GitHostAdded
                    | HistoryOperation::GitHostRemoved => e
                        .binding_ids
                        .iter()
                        .find_map(|id| self.state.git_hosts.iter().find(|git| &git.id == id))
                        .map_or_else(|| "Removed Git host".to_owned(), |git| git.host.clone()),
                    _ => {
                        let known: Vec<_> = e
                            .binding_ids
                            .iter()
                            .filter_map(|id| self.state.bindings.iter().find(|b| &b.id == id))
                            .collect();
                        match known.first() {
                            Some(first) if known.len() == e.binding_ids.len() => format!(
                                "{} · {}",
                                known.iter().map(|b| b.alias.as_str()).collect::<Vec<_>>().join(", "),
                                first.project.display()
                            ),
                            _ => format!("{} binding(s)", e.binding_ids.len()),
                        }
                    }
                };
                let caller = match operation {
                    HistoryOperation::PairRequest => "New client".to_owned(),
                    HistoryOperation::GitHostAdded | HistoryOperation::GitHostRemoved => "Desktop".to_owned(),
                    _ => self.pair_name(&e.peer, None),
                };
                (operation, caller, scope, e.environment.clone())
            }
        };
        HistoryRow {
            time: e.utc.clone(),
            operation,
            caller,
            project,
            client,
            scope,
            environment,
            outcome: HistoryOutcome::read(&e.outcome),
            receipt: e.receipt.clone(),
        }
    }

    /// Project only completed requests for this enrollment and vault. Never format the
    /// display history, which also contains actions and labels belonging to other clients.
    pub(super) fn recent_activity(&self, pair: &str) -> Vec<super::protocol::ActivityRow> {
        use super::protocol::{ActivityOutcome, ActivityRow, MAX_OVERVIEW_ACTIVITY, RequestKind};
        self.state
            .events
            .iter()
            .rev()
            .filter(|e| e.vault == self.vault && e.peer == pair)
            .filter_map(|e| {
                let kind = match e.operation.as_str() {
                    "launch" => RequestKind::Launch,
                    "workflow" => RequestKind::WorkflowStatus,
                    "git_credential" => RequestKind::GitCredential,
                    _ => return None,
                };
                let outcome = match e.outcome.as_str() {
                    "approved" | "delivered" if e.granted => ActivityOutcome::Covered,
                    "approved" | "delivered" => ActivityOutcome::Approved,
                    "denied" => ActivityOutcome::Denied,
                    "expired" => ActivityOutcome::Expired,
                    "cancelled" => ActivityOutcome::Cancelled,
                    _ => return None,
                };
                // A Git credential request has no project, and the client learns no host here.
                let project = if kind == RequestKind::GitCredential {
                    None
                } else {
                    let binding = e
                        .binding_ids
                        .iter()
                        .find_map(|id| self.state.bindings.iter().find(|b| &b.id == id))?;
                    Some(binding.project.to_str()?.to_owned())
                };
                let time = u64::try_from(e.utc.parse::<jiff::Timestamp>().ok()?.as_second()).ok()?;
                Some(ActivityRow {
                    kind,
                    outcome,
                    time,
                    project,
                    environment: e.environment.clone(),
                })
            })
            .take(MAX_OVERVIEW_ACTIVITY + 1)
            .collect()
    }

    /// Newest first, for the vault in use.
    pub(super) fn history_rows(&self) -> Vec<HistoryRow> {
        // A grant's later records name only the grant, so its project comes from the record
        // that created it. Identifiers restart with the desktop: the latest one before wins.
        let mut granted: std::collections::BTreeMap<&str, &str> = std::collections::BTreeMap::new();
        let mut rows: Vec<_> = self
            .state
            .events
            .iter()
            .filter(|e| e.vault == self.vault)
            .map(|e| {
                let mut row = self.row(e);
                match &e.grant {
                    Some(GrantRecord::GrantCreated(created)) => {
                        granted.insert(&created.grant, &created.project);
                    }
                    Some(GrantRecord::GrantUsed { grant, .. } | GrantRecord::GrantEnded { grant, .. }) => {
                        row.project = granted.get(grant.as_str()).map(PathBuf::from);
                    }
                    None => {}
                }
                row
            })
            .collect();
        rows.reverse();
        rows
    }

    /// When `pair` last made a request, in any vault: a run, a fill, a workflow status or a Git
    /// credential, whatever its outcome. UTC, RFC 3339. `None` when the record holds none.
    pub(super) fn last_request(&self, pair: &str) -> Option<String> {
        let request = |operation: &str| matches!(operation, "launch" | "fill" | "workflow" | "git_credential");
        self.state
            .events
            .iter()
            .rev()
            .find(|e| e.peer == pair && request(&e.operation))
            .map(|e| e.utc.clone())
    }

    /// The time from which the record of requests is complete. `None`: nothing has ever been
    /// dropped, so it is complete from the start. `Some(t)`: a budget is full and the oldest
    /// record it keeps is from `t`, so a request made before `t` may have been trimmed away.
    /// The two budgets drop their oldest records separately, so the later boundary counts.
    pub(super) fn request_record_from(&self) -> Option<String> {
        let mut boundary: Option<String> = None;
        for (uses, kept) in [(true, KEPT_GRANT_USES), (false, KEPT_RECORDS)] {
            let class: Vec<&Event> = self
                .state
                .events
                .iter()
                .filter(|e| e.completed() && e.grant_use() == uses)
                .collect();
            if class.len() < kept {
                continue;
            }
            let Some(oldest) = class.first() else { continue };
            let later = match &boundary {
                Some(current) => {
                    let parse = |text: &str| text.parse::<jiff::Timestamp>().ok();
                    match (parse(current), parse(&oldest.utc)) {
                        (Some(a), Some(b)) => b > a,
                        _ => oldest.utc > *current,
                    }
                }
                None => true,
            };
            if later {
                boundary = Some(oldest.utc.clone());
            }
        }
        boundary
    }

    pub(super) fn history(&self) -> Vec<String> {
        self.history_rows()
            .into_iter()
            .map(|row| {
                let mut line = format!("{} · {} · {}", row.time, row.caller, row.operation.label());
                if row.operation.kind().is_some()
                    || row.environment.is_some()
                    || matches!(row.operation, HistoryOperation::Grant(_))
                {
                    line.push_str(&format!(" · {}", row.scope));
                }
                if let Some(environment) = &row.environment {
                    line.push_str(&format!(" · {environment}"));
                }
                if row.operation.kind().is_none() {
                    line.push_str(&format!(" · {}", row.outcome.label()));
                }
                if let Some(receipt) = &row.receipt {
                    line.push_str(&format!(" ({receipt})"));
                }
                line
            })
            .collect()
    }
}

/// What a history row describes. Requests and administrative actions share one list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HistoryOperation {
    Run,
    WorkflowStatus,
    Scan,
    Worktree,
    Fill,
    /// A client asked to pair. The stored pair has its own `Admin(Pair)` row.
    PairRequest,
    GitCredential,
    /// The person let an entry answer Git for a host, or stopped that.
    GitHostAdded,
    GitHostRemoved,
    Admin(AdminKind),
    /// A grant was created, used or ended.
    Grant(GrantKind),
    /// An operation name this build does not know.
    Other,
}

impl HistoryOperation {
    /// Every filterable operation, in display order.
    #[allow(dead_code, reason = "the project-first screen filters by these")]
    pub(crate) const ALL: [Self; 17] = [
        Self::Run,
        Self::WorkflowStatus,
        Self::Scan,
        Self::Worktree,
        Self::Fill,
        Self::GitCredential,
        Self::PairRequest,
        Self::GitHostAdded,
        Self::GitHostRemoved,
        Self::Admin(AdminKind::Enable),
        Self::Admin(AdminKind::Disable),
        Self::Admin(AdminKind::Pair),
        Self::Admin(AdminKind::Revoke),
        Self::Admin(AdminKind::Bind),
        Self::Admin(AdminKind::Unbind),
        Self::Admin(AdminKind::ClientPaused),
        Self::Admin(AdminKind::ClientResumed),
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::WorkflowStatus => "workflow status",
            Self::Scan => "project scan",
            Self::Worktree => "copy bindings",
            Self::Fill => "fill",
            Self::PairRequest => "pair request",
            Self::GitCredential => "git credential",
            Self::GitHostAdded => "add git host",
            Self::GitHostRemoved => "remove git host",
            Self::Admin(kind) => kind.as_str(),
            Self::Grant(kind) => kind.as_str(),
            Self::Other => "other",
        }
    }

    /// The administrative kind, if this is not a request.
    pub(crate) fn kind(self) -> Option<AdminKind> {
        match self {
            Self::Admin(kind) => Some(kind),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HistoryOutcome {
    /// Intent is recorded and the result is not yet known.
    Pending,
    Approved,
    Delivered,
    Denied,
    Cancelled,
    Expired,
    Failed,
    /// The desktop stopped between intent and receipt. A value may have been released.
    Unknown,
    /// An administrative action, stored together with its change.
    Done,
}

impl HistoryOutcome {
    fn read(stored: &str) -> Self {
        match stored {
            "intent" => Self::Pending,
            "approved" => Self::Approved,
            "delivered" => Self::Delivered,
            "denied" => Self::Denied,
            "cancelled" => Self::Cancelled,
            "expired" => Self::Expired,
            "failed" => Self::Failed,
            DONE => Self::Done,
            _ => Self::Unknown,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Delivered => "delivered",
            Self::Denied => "denied",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
            Self::Done => "done",
        }
    }
}

/// One history row for display. It holds no entry title and no field value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct HistoryRow {
    /// UTC, RFC 3339.
    pub time: String,
    pub operation: HistoryOperation,
    /// Pair label resolved when read, or `Desktop` for an administrative action.
    pub caller: String,
    /// The project folder the row is about, for the project filter. `None` when the row
    /// names no project or its bindings are gone.
    pub project: Option<PathBuf>,
    /// Identifier of the pair that asked or that the action targeted, for the client filter.
    pub client: Option<String>,
    /// Aliases and project, or the client an administrative action targeted.
    pub scope: String,
    /// Named environment of a run, bind or unbind. `None` is the default or not applicable.
    pub environment: Option<String>,
    pub outcome: HistoryOutcome,
    /// Delivery receipt of a run or fill, for example `received`.
    pub receipt: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn crash_tail_and_unacknowledged_intent_recover_without_replay() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        let token = super::super::random_id();
        let id = store.add_pair(Role::Terminal, "Test terminal", &token).unwrap();
        let event = store.intent(&id, "launch", vec![], None).unwrap();
        drop(store);
        let path = root.path().join("policy.log");
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"partial")
            .unwrap();
        let recovered = Store::open(root.path()).unwrap();
        assert_eq!(recovered.authenticate(Role::Terminal, &token), Some(id));
        assert!(recovered.authenticate(Role::Browser, &token).is_none());
        assert!(
            recovered
                .state
                .events
                .iter()
                .any(|r| r.id == event && r.outcome == "unknown")
        );
        let log = fs::read_to_string(path).unwrap();
        assert!(!log.contains(&token));
        assert!(!log.contains("partial"));
    }
    #[test]
    fn storage_failure_cancels_pending_writes_and_preserves_previous_commit() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        store.intent("peer", "fill", vec![], None).unwrap();
        let old = root.path().join("saved");
        fs::rename(&store.path, &old).unwrap();
        std::os::unix::fs::symlink(&old, &store.path).unwrap();
        assert!(store.intent("peer", "launch", vec![], None).is_err());
        assert!(!store.writable());
        drop(store);
        assert!(Store::open(root.path()).is_err());
        assert!(!fs::read_to_string(old).unwrap().contains("launch"));
    }
    #[test]
    fn reopening_after_failed_write_sync_compaction_or_commit_restores_the_prior_policy() {
        for stage in [
            WriteStage::Appended,
            WriteStage::Synced,
            WriteStage::ClearMarker,
            WriteStage::Compacted,
        ] {
            let root = tempfile::tempdir().unwrap();
            let mut store = Store::open(root.path()).unwrap();
            let kept = store.add_pair(Role::Terminal, "Kept", "synthetic-kept").unwrap();
            let committed = serde_json::to_value(&store.state).unwrap();
            if stage == WriteStage::Compacted {
                // Expand the log with complete copies of its last committed state.
                let frame = fs::read(&store.path).unwrap();
                let mut log = open_log(&store.path, false).unwrap();
                while log.metadata().unwrap().len() < ROTATE_BYTES {
                    log.write_all(&frame).unwrap();
                }
                log.sync_all().unwrap();
            }
            store.interrupt = Some(stage);
            assert!(
                store
                    .add_pair(Role::Terminal, "Uncommitted", "synthetic-dropped")
                    .is_err()
            );
            assert!(!store.writable());
            let disk = fs::read_to_string(&store.path).unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(disk.lines().last().unwrap()).unwrap(),
                committed
            );
            drop(store);
            let mut reopened = Store::open(root.path()).unwrap();
            assert_eq!(serde_json::to_value(&reopened.state).unwrap(), committed);
            assert_eq!(reopened.authenticate(Role::Terminal, "synthetic-kept"), Some(kept));
            assert!(reopened.authenticate(Role::Terminal, "synthetic-dropped").is_none());
            assert!(reopened.admin(AdminRecord::Enable {}).is_ok());
        }
    }

    #[test]
    fn an_interrupted_complete_append_is_discarded_using_the_durable_rollback_marker() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        let kept = store.add_pair(Role::Terminal, "Kept", "synthetic-first").unwrap();
        let previous = fs::read(&store.path).unwrap();
        store.add_pair(Role::Terminal, "Discarded", "synthetic-second").unwrap();
        // Simulate a process dying after the new frame reached disk but before the
        // transaction committed by clearing its rollback marker.
        store
            .lock
            .write_all_at(&(previous.len() as u64).to_le_bytes(), 0)
            .unwrap();
        store.lock.sync_all().unwrap();
        drop(store);
        let reopened = Store::open(root.path()).unwrap();
        assert_eq!(fs::read(&reopened.path).unwrap(), previous);
        assert_eq!(reopened.state.pairs.len(), 1);
        assert_eq!(reopened.state.pairs[0].id, kept);
        assert!(reopened.authenticate(Role::Terminal, "synthetic-second").is_none());
    }

    #[test]
    fn second_writer_is_refused_while_the_store_is_open() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        assert!(Store::open(root.path()).is_err());
        drop(store);
        assert!(Store::open(root.path()).is_ok());
    }

    #[test]
    fn newest_five_hundred_completed_events_survive_compaction() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        store
            .update(|s| {
                for i in 0..510 {
                    s.events.push(Event {
                        vault: String::new(),
                        id: i.to_string(),
                        peer: "pair".into(),
                        operation: "launch".into(),
                        binding_ids: vec![],
                        utc: "test".into(),
                        outcome: if i == 0 { "intent" } else { "delivered" }.into(),
                        receipt: None,
                        environment: None,
                        admin: None,
                        grant: None,
                        granted: false,
                    });
                }
            })
            .unwrap();
        assert_eq!(store.state.events.len(), 501);
        assert_eq!(store.state.events[1].id, "10");
        for _ in 0..35 {
            store.update(|_| {}).unwrap();
        }
        assert!(store.path.metadata().unwrap().len() < ROTATE_BYTES);
        drop(store);
        let opened = Store::open(root.path()).unwrap();
        assert_eq!(opened.state.events.len(), 500);
    }

    const OLD_JOURNAL: &str = include_str!("fixtures/policy-before-environments.log");

    fn sample(vault: &str, environment: Option<&str>, entry: &str) -> Binding {
        Binding {
            id: super::super::random_id(),
            vault_path: PathBuf::from(vault),
            vault_root: "synthetic-root".into(),
            project: PathBuf::from("/synthetic/project"),
            environment: environment.map(str::to_owned),
            alias: "sample".into(),
            purpose: BindingPurpose::Run,
            entry: entry.into(),
            field: "Password".into(),
            destination: None,
        }
    }

    fn lines(store: &Store) -> Vec<serde_json::Value> {
        fs::read_to_string(&store.path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn kinds(state: &serde_json::Value) -> Vec<String> {
        state["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| !e["admin"].is_null())
            .map(|e| e["admin"]["kind"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn the_uses_of_a_grant_never_push_other_records_out_of_history() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        let pair = store
            .add_pair(Role::Terminal, "Terminal", "synthetic-pair-token")
            .unwrap();
        for _ in 0..40 {
            store.admin(AdminRecord::Enable {}).unwrap();
        }
        let before = store.history_rows().len();
        // Far more uses than either budget: each writes its release and its count.
        for used in 1..=(KEPT_RECORDS as u32 + 50) {
            let event = store.granted_intent(&pair, vec![], None).unwrap();
            store
                .grant(
                    &pair,
                    GrantRecord::GrantUsed {
                        grant: "grant-1".into(),
                        used,
                    },
                )
                .unwrap();
            store.finish(&event, "delivered", Some("received")).unwrap();
        }
        let rows = store.history_rows();
        let uses = rows
            .iter()
            .filter(|r| {
                matches!(
                    r.operation,
                    HistoryOperation::Run | HistoryOperation::Grant(GrantKind::GrantUsed)
                )
            })
            .count();
        assert_eq!(uses, KEPT_GRANT_USES);
        // The pairing and every earlier record are all still there.
        assert_eq!(rows.len() - uses, before);
        assert!(
            rows.iter()
                .any(|r| r.operation == HistoryOperation::Admin(AdminKind::Pair))
        );
        // The newest use is kept and the oldest is gone.
        assert_eq!(rows[0].scope, format!("grant-1 · use {}", KEPT_RECORDS + 50));
        drop(store);
        assert_eq!(Store::open(root.path()).unwrap().history_rows().len(), rows.len());
    }

    #[test]
    fn a_journal_written_before_client_labels_and_grants_loads_and_keeps_loading() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("policy.log");
        fs::write(&path, OLD_JOURNAL).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!OLD_JOURNAL.contains("\"client\"") && !OLD_JOURNAL.contains("\"grant\""));
        let mut store = Store::open(root.path()).unwrap();
        assert_eq!(store.state.pairs.len(), 1);
        assert!(store.state.pairs[0].client.is_none());
        // A labelled pair and a grant record are added beside the old content.
        assert!(
            store
                .add_labelled_pair(Role::Terminal, "New", Some("../x"), None, "bad")
                .is_err()
        );
        let labelled = store
            .add_labelled_pair(Role::Terminal, "New", Some("editor-2"), None, "synthetic-new-token")
            .unwrap();
        let pair = store.state.pairs[0].id.clone();
        store
            .grant(
                &pair,
                GrantRecord::GrantEnded {
                    grant: "grant-1".into(),
                    reason: oxidevault_access::history::GrantEndReason::Stopped,
                },
            )
            .unwrap();
        drop(store);
        let text = fs::read_to_string(&path).unwrap();
        let last = text.lines().last().unwrap();
        // The old pair gains no member, so its stored form is unchanged.
        assert_eq!(last.matches("\"client\"").count(), 1);
        let mut reopened = Store::open(root.path()).unwrap();
        assert!(reopened.state.pairs[0].client.is_none());
        assert!(
            reopened
                .authenticate(Role::Terminal, "synthetic-old-pair-token")
                .is_some()
        );
        let new = reopened.state.pairs.iter().find(|p| p.id == labelled).unwrap();
        assert_eq!(new.client.as_deref(), Some("editor-2"));
        reopened.vault = String::new();
        let rows = reopened.history_rows();
        assert_eq!(rows[0].operation, HistoryOperation::Grant(GrantKind::GrantEnded));
        assert_eq!(rows[0].scope, "grant-1 · stopped");
    }

    /// A synthetic journal in the shape the Sprint 09 build writes: labelled pairs, bindings
    /// for the default and a named environment and a workflow, projects, and administrative,
    /// run and grant records.
    const SPRINT_09_JOURNAL: &str = include_str!("fixtures/policy-sprint-09.log");

    // @see docs/specs/300-local-access/spec.md [FR-5]
    // @see docs/specs/300-local-access/design.md [DES-STORE]
    /// A journal written by the Sprint 09 build opens unchanged: pairs and bindings load
    /// intact, the state reads back to the same bytes, and a save writes it back without loss.
    #[test]
    fn a_journal_written_by_the_sprint_09_build_opens_unchanged() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("policy.log");
        fs::write(&path, SPRINT_09_JOURNAL).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let mut store = Store::open(root.path()).unwrap();
        // Nothing was rewritten on open, and the state serializes to the stored line.
        assert_eq!(fs::read_to_string(&path).unwrap(), SPRINT_09_JOURNAL);
        assert_eq!(
            format!("{}\n", serde_json::to_string(&store.state).unwrap()),
            SPRINT_09_JOURNAL
        );
        let pairs = &store.state.pairs;
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].client.as_deref(), Some("editor-2"));
        assert_eq!(pairs[0].created.as_deref(), Some("2026-12-01T09:00:00Z"));
        assert!(pairs[1].client.is_none());
        assert!(
            store
                .authenticate(Role::Terminal, "synthetic-sprint-09-pair-token")
                .is_some()
        );
        assert!(
            store
                .authenticate(Role::Browser, "synthetic-sprint-09-browser-token")
                .is_some()
        );
        let bindings = &store.state.bindings;
        assert_eq!(bindings.len(), 3);
        assert_eq!(bindings[1].environment.as_deref(), Some("staging"));
        assert_eq!(bindings[1].field, "UserName");
        assert_eq!(bindings[2].destination, Some((11, 15)));
        assert!(matches!(bindings[2].purpose, BindingPurpose::Workflow { .. }));
        assert_eq!(store.state.projects.len(), 2);
        let before = lines(&store).pop().unwrap();
        // A save: every stored member is written back as it was, beside the new record.
        store.vault = "c9".repeat(32);
        store.admin(AdminRecord::Enable {}).unwrap();
        drop(store);
        let mut reopened = Store::open(root.path()).unwrap();
        reopened.vault = "c9".repeat(32);
        let after = lines(&reopened).pop().unwrap();
        for member in ["version", "pairs", "bindings", "projects"] {
            assert_eq!(after[member], before[member], "{member}");
        }
        let events = after["events"].as_array().unwrap();
        assert_eq!(events.len(), before["events"].as_array().unwrap().len() + 1);
        assert_eq!(events[..events.len() - 1], before["events"].as_array().unwrap()[..]);
        let rows = reopened.history_rows();
        assert!(
            rows.iter()
                .any(|row| row.operation == HistoryOperation::Grant(GrantKind::GrantEnded))
        );
    }

    fn git_host(vault: &str, host: &str) -> GitHost {
        GitHost {
            id: super::super::random_id(),
            vault_path: PathBuf::from(vault),
            vault_root: "synthetic-root".into(),
            host: host.into(),
            entry: "synthetic-entry".into(),
            field: "Password".into(),
        }
    }

    // @see docs/specs/420-git-helper/spec.md [FR-3]
    // @see docs/specs/420-git-helper/design.md [DES-REPLY]
    /// One credential for each host and port of a vault, kept across a reopen.
    #[test]
    fn a_git_host_is_unique_in_its_vault_and_survives_a_reopen() {
        const VAULT: &str = "/synthetic/a.kdbx";
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        store.admin(AdminRecord::Enable {}).unwrap();
        // Without a Git host the stored form has no member for them.
        assert!(!fs::read_to_string(&store.path).unwrap().contains("git_hosts"));
        let first = git_host(VAULT, "git.example.com");
        store.bind_git_host(first.clone()).unwrap();
        let refused = store.bind_git_host(git_host(VAULT, "git.example.com")).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        // A host that is not in its stored form could shadow another, so it never gets in.
        for text in ["Git.example.com", "git.example.com:0443", "https://git.example.com", ""] {
            let refused = store.bind_git_host(git_host(VAULT, text)).unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{text}");
        }
        store.bind_git_host(git_host(VAULT, "git.example.com:443")).unwrap();
        store
            .bind_git_host(git_host("/synthetic/b.kdbx", "git.example.com"))
            .unwrap();
        drop(store);
        let mut reopened = Store::open(root.path()).unwrap();
        assert_eq!(reopened.state.git_hosts.len(), 3);
        assert!(reopened.state.git_hosts[0] == first);
        // Neither the pair and binding removal nor a second removal touches it.
        assert!(reopened.revoke(&first.id).is_err());
        reopened.remove_git_host(&first.id).unwrap();
        assert_eq!(
            reopened.remove_git_host(&first.id).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        drop(reopened);
        let reopened = Store::open(root.path()).unwrap();
        assert_eq!(reopened.state.git_hosts.len(), 2);
        let rows = reopened.history_rows();
        assert_eq!(rows[0].operation, HistoryOperation::GitHostRemoved);
        assert_eq!(rows[0].scope, "Removed Git host");
        // No history record holds a host, only the bindings do.
        let state = lines(&reopened).pop().unwrap();
        assert!(!state["events"].to_string().contains("example.com"));
    }

    #[test]
    fn a_failed_write_adds_and_removes_no_git_host() {
        const VAULT: &str = "/synthetic/a.kdbx";
        for removing in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let mut store = Store::open(root.path()).unwrap();
            let kept = git_host(VAULT, "kept.example.com");
            store.bind_git_host(kept.clone()).unwrap();
            store.interrupt = Some(WriteStage::Synced);
            let result = if removing {
                store.remove_git_host(&kept.id)
            } else {
                store.bind_git_host(git_host(VAULT, "dropped.example.com"))
            };
            assert!(result.is_err());
            drop(store);
            let reopened = Store::open(root.path()).unwrap();
            assert!(reopened.state.git_hosts == [kept]);
        }
    }

    #[test]
    fn an_unanswered_git_request_reads_as_unknown_after_a_restart() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        let pair = store
            .add_pair(Role::Terminal, "Terminal", "synthetic-git-pair")
            .unwrap();
        let host = git_host("/synthetic/a.kdbx", "git.example.com");
        store.bind_git_host(host.clone()).unwrap();
        store
            .intent(&pair, "git_credential", vec![host.id.clone()], None)
            .unwrap();
        assert!(store.last_request(&pair).is_some());
        drop(store);
        let reopened = Store::open(root.path()).unwrap();
        let rows = reopened.history_rows();
        assert_eq!(rows[0].operation, HistoryOperation::GitCredential);
        assert_eq!(rows[0].outcome, HistoryOutcome::Unknown);
        assert_eq!(rows[0].scope, "git.example.com");
        assert!(reopened.recent_activity(&pair).is_empty());
    }

    #[test]
    fn journal_written_before_environments_loads_in_the_default_environment() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("policy.log");
        fs::write(&path, OLD_JOURNAL).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!OLD_JOURNAL.contains("environment") && !OLD_JOURNAL.contains("projects"));
        let mut store = Store::open(root.path()).unwrap();
        assert_eq!(store.state.bindings.len(), 2);
        assert!(store.state.bindings.iter().all(|b| b.environment.is_none()));
        assert!(store.state.projects.is_empty());
        assert_eq!(store.state.bindings[1].destination, Some((11, 15)));
        assert!(store.state.pairs[0].created.is_none());
        assert!(store.authenticate(Role::Terminal, "synthetic-old-pair-token").is_some());
        // The old run keeps its place in history and names no environment.
        store.vault = "c3".repeat(32);
        let rows = store.history_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].operation, HistoryOperation::Run);
        assert_eq!(rows[0].outcome, HistoryOutcome::Delivered);
        assert_eq!(rows[0].environment, None);
        // The same alias bound for a named environment sits beside the old binding.
        let mut staging = store.state.bindings[0].clone();
        staging.id = super::super::random_id();
        staging.environment = Some("staging".into());
        store.bind(staging).unwrap();
        assert_eq!(store.state.bindings.len(), 3);
        drop(store);
        let reopened = Store::open(root.path()).unwrap();
        assert_eq!(
            reopened
                .state
                .bindings
                .iter()
                .filter(|b| b.alias == "sample")
                .map(|b| b.environment.as_deref())
                .collect::<Vec<_>>(),
            [None, Some("staging")]
        );
    }

    #[test]
    fn the_environment_is_part_of_a_binding_identity() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        store.bind(sample("/synthetic/a.kdbx", None, "entry-one")).unwrap();
        store
            .bind(sample("/synthetic/a.kdbx", Some("staging"), "entry-two"))
            .unwrap();
        store
            .bind(sample("/synthetic/a.kdbx", Some("prod"), "entry-three"))
            .unwrap();
        assert_eq!(store.state.bindings.len(), 3);
        // Binding again in one environment replaces only that environment's binding.
        store
            .bind(sample("/synthetic/a.kdbx", Some("staging"), "entry-four"))
            .unwrap();
        let entry = |environment: Option<&str>| {
            store
                .state
                .bindings
                .iter()
                .find(|b| b.environment.as_deref() == environment)
                .map(|b| b.entry.clone())
        };
        assert_eq!(store.state.bindings.len(), 3);
        assert_eq!(entry(None).as_deref(), Some("entry-one"));
        assert_eq!(entry(Some("staging")).as_deref(), Some("entry-four"));
        assert_eq!(entry(Some("prod")).as_deref(), Some("entry-three"));
    }

    #[test]
    fn each_administrative_action_shares_one_journal_write_with_its_change() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        store.vault = "synthetic-vault".into();
        store.admin(AdminRecord::Enable {}).unwrap();
        let pair = store
            .add_pair(Role::Terminal, "Synthetic label", "synthetic-token")
            .unwrap();
        let first = sample("/synthetic/a.kdbx", Some("staging"), "entry-one");
        let first_id = first.id.clone();
        store.bind(first).unwrap();
        let second = sample("/synthetic/a.kdbx", Some("staging"), "entry-two");
        let second_id = second.id.clone();
        store.bind(second).unwrap();
        assert_eq!(store.revoke(&second_id).unwrap(), AdminKind::Unbind);
        assert_eq!(store.revoke(&pair).unwrap(), AdminKind::Revoke);
        assert!(store.revoke("unknown").is_err());
        store.admin(AdminRecord::Disable {}).unwrap();
        let log = lines(&store);
        // One line per action. Each line holds the change and every record written so far.
        assert_eq!(log.len(), 7);
        assert_eq!(kinds(&log[0]), ["enable"]);
        assert_eq!(kinds(&log[1]), ["enable", "pair"]);
        assert_eq!(log[1]["pairs"][0]["id"], pair.as_str());
        assert_eq!(log[1]["events"][1]["admin"]["pair"], pair.as_str());
        assert_eq!(kinds(&log[2]), ["enable", "pair", "bind"]);
        assert_eq!(log[2]["bindings"][0]["id"], first_id.as_str());
        assert_eq!(log[2]["events"][2]["admin"]["environment"], "staging");
        // Binding the same identity again records the removal and the new binding together.
        assert_eq!(kinds(&log[3]), ["enable", "pair", "bind", "unbind", "bind"]);
        assert_eq!(log[3]["events"][3]["admin"]["binding"], first_id.as_str());
        assert_eq!(log[3]["bindings"].as_array().unwrap().len(), 1);
        assert_eq!(log[3]["bindings"][0]["id"], second_id.as_str());
        assert_eq!(kinds(&log[4]).last().map(String::as_str), Some("unbind"));
        assert!(log[4]["bindings"].as_array().unwrap().is_empty());
        assert_eq!(kinds(&log[5]).last().map(String::as_str), Some("revoke"));
        assert!(log[5]["pairs"].as_array().unwrap().is_empty());
        assert_eq!(kinds(&log[6]).last().map(String::as_str), Some("disable"));
        // A record holds only the fields its kind allows. The pair label is not one of them.
        for event in log[6]["events"].as_array().unwrap() {
            let record = event["admin"].as_object().unwrap();
            let kind: AdminKind = serde_json::from_value(record["kind"].clone()).unwrap();
            assert!(record.keys().all(|key| kind.allowed_fields().contains(&key.as_str())));
            assert!(!event.to_string().contains("Synthetic label"));
        }
        let rows = store.history_rows();
        assert_eq!(
            rows.iter().map(|r| r.operation.label()).collect::<Vec<_>>(),
            [
                "disable", "revoke", "unbind", "bind", "unbind", "bind", "pair", "enable"
            ]
        );
        assert!(
            rows.iter()
                .all(|r| r.outcome == HistoryOutcome::Done && r.caller == "Desktop")
        );
        assert_eq!(rows[3].environment.as_deref(), Some("staging"));
        assert_eq!(rows[3].scope, "sample · /synthetic/project");
        // The revoked pair is named by role and identifier, since its label left with it.
        assert!(rows[1].scope.starts_with("Removed client (Terminal"));
        let text = store.history();
        assert!(text[3].contains("bind") && text[3].contains("staging") && !text[3].ends_with('Z'));
        assert!(text.iter().all(|line| line.contains("Z · Desktop · ")));
    }

    // @see docs/specs/300-local-access/spec.md [FR-5] [NFR-1]
    // @see docs/specs/300-local-access/design.md [DES-STORE]
    #[test]
    fn a_failed_write_leaves_neither_the_change_nor_its_record() {
        type Action = fn(&mut Store, &str, &str) -> bool;
        let actions: [(&str, Action); 7] = [
            ("enable", |s, _, _| s.admin(AdminRecord::Enable {}).is_err()),
            ("disable", |s, _, _| s.admin(AdminRecord::Disable {}).is_err()),
            ("pair", |s, _, _| {
                s.add_pair(Role::Browser, "Other", "other-token").is_err()
            }),
            ("revoke", |s, pair, _| s.revoke(pair).is_err()),
            ("bind", |s, _, _| {
                s.bind(sample("/synthetic/a.kdbx", Some("prod"), "entry-two")).is_err()
            }),
            ("unbind", |s, _, binding| s.revoke(binding).is_err()),
            ("project", |s, _, _| {
                s.add_project(Project {
                    vault_path: "/synthetic/a.kdbx".into(),
                    vault_root: "synthetic-root".into(),
                    project: "/synthetic/other".into(),
                    environment: None,
                })
                .is_err()
            }),
        ];
        for (name, action) in actions {
            let root = tempfile::tempdir().unwrap();
            let mut store = Store::open(root.path()).unwrap();
            let pair = store.add_pair(Role::Terminal, "Kept", "kept-token").unwrap();
            let kept = sample("/synthetic/a.kdbx", None, "entry-one");
            let binding = kept.id.clone();
            store.bind(kept).unwrap();
            let before = serde_json::to_string(&store.state).unwrap();
            let old = root.path().join("saved");
            fs::rename(&store.path, &old).unwrap();
            let saved = fs::read(&old).unwrap();
            std::os::unix::fs::symlink(&old, &store.path).unwrap();
            assert!(action(&mut store, &pair, &binding), "{name} must report the failure");
            assert_eq!(serde_json::to_string(&store.state).unwrap(), before, "{name}");
            assert_eq!(fs::read(&old).unwrap(), saved, "{name}");
            // The store stays closed to writes, so no later request can be approved.
            assert!(!store.writable(), "{name}");
            assert!(store.admin(AdminRecord::Enable {}).is_err(), "{name}");
            assert!(store.intent(&pair, "launch", vec![], None).is_err(), "{name}");
            assert!(store.authenticate(Role::Terminal, "kept-token").is_some(), "{name}");
            drop(store);
            assert!(Store::open(root.path()).is_err(), "{name}");
        }
    }

    #[test]
    fn administrative_records_count_toward_the_five_hundred_kept() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        store
            .update(|s| {
                for _ in 0..499 {
                    s.events.push(admin_event("", AdminRecord::Enable {}));
                }
            })
            .unwrap();
        let open = store.intent("pair", "launch", vec![], Some("staging".into())).unwrap();
        for _ in 0..3 {
            store.admin(AdminRecord::Disable {}).unwrap();
        }
        // 500 completed records and the unresolved intent, which is never rotated out.
        assert_eq!(store.state.events.len(), 501);
        assert!(store.state.events.iter().any(|e| e.id == open));
        let rows = store.history_rows();
        assert_eq!(rows[0].operation, HistoryOperation::Admin(AdminKind::Disable));
        assert_eq!(
            rows.iter()
                .filter(|r| r.operation == HistoryOperation::Admin(AdminKind::Enable))
                .count(),
            497
        );
        let run = rows.iter().find(|r| r.operation == HistoryOperation::Run).unwrap();
        assert_eq!(run.environment.as_deref(), Some("staging"));
        assert_eq!(run.outcome, HistoryOutcome::Pending);
        drop(store);
        // On reopen the unmatched intent becomes `unknown`, a completed record like the others.
        assert_eq!(Store::open(root.path()).unwrap().state.events.len(), 500);
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-3]
    // @see docs/specs/310-project-bindings/design.md [DES-BIND]
    #[test]
    fn removing_a_project_removes_its_bindings_in_one_write() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        let project = |environment: Option<&str>| Project {
            vault_path: "/synthetic/a.kdbx".into(),
            vault_root: "synthetic-root".into(),
            project: "/synthetic/project".into(),
            environment: environment.map(str::to_owned),
        };
        store.add_project(project(Some("staging"))).unwrap();
        store.add_project(project(Some("staging"))).unwrap();
        assert_eq!(store.state.projects.len(), 1);
        store
            .bind(sample("/synthetic/a.kdbx", Some("staging"), "entry-one"))
            .unwrap();
        store.bind(sample("/synthetic/a.kdbx", None, "entry-two")).unwrap();
        let written = lines(&store).len();
        store.remove_project(&project(Some("staging"))).unwrap();
        let log = lines(&store);
        assert_eq!(log.len(), written + 1);
        assert_eq!(kinds(&log[written]), ["bind", "bind", "unbind"]);
        assert!(store.state.projects.is_empty());
        assert_eq!(store.state.bindings.len(), 1);
        assert!(store.state.bindings[0].environment.is_none());
        drop(store);
        assert!(Store::open(root.path()).unwrap().state.projects.is_empty());
    }

    // @see docs/specs/300-local-access/spec.md [FR-5]
    // @see docs/specs/300-local-access/design.md [DES-STORE]
    /// A client's last request is the newest request record of that client in any
    /// vault, and the record says from when it is complete once a budget has been trimmed.
    #[test]
    fn the_last_request_and_the_start_of_a_complete_record_come_from_the_events() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        let pair = store
            .add_pair(Role::Terminal, "Synthetic terminal", &super::super::random_id())
            .unwrap();
        assert_eq!(store.last_request(&pair), None);
        assert_eq!(store.request_record_from(), None);
        let event = |peer: &str, operation: &str, utc: &str, vault: &str| Event {
            vault: vault.into(),
            id: super::super::random_id(),
            peer: peer.into(),
            operation: operation.into(),
            binding_ids: vec![],
            utc: utc.into(),
            outcome: "denied".into(),
            receipt: None,
            environment: None,
            admin: None,
            grant: None,
            granted: false,
        };
        store.state.events = vec![
            event(&pair, "launch", "2026-12-01T10:00:00Z", "vault-a"),
            event(&pair, "fill", "2026-12-05T10:00:00Z", "vault-b"),
            event("other", "launch", "2026-12-09T10:00:00Z", "vault-a"),
            event(&pair, "pair", "2026-12-10T10:00:00Z", "vault-a"),
        ];
        // The newest request of this client, in another vault too. A pairing is not a request.
        assert_eq!(store.last_request(&pair).as_deref(), Some("2026-12-05T10:00:00Z"));
        assert_eq!(store.last_request("nobody"), None);
        // Under the budget nothing has been dropped.
        assert_eq!(store.request_record_from(), None);
        // A full budget may have dropped older records: the record is complete from its oldest.
        store.state.events = (0..KEPT_RECORDS)
            .map(|n| {
                event(
                    "other",
                    "launch",
                    &format!("2026-12-{:02}T10:00:00Z", 1 + n * 14 / KEPT_RECORDS),
                    "v",
                )
            })
            .collect();
        assert_eq!(store.request_record_from().as_deref(), Some("2026-12-01T10:00:00Z"));
        // The later boundary of the two budgets counts.
        let mut uses = event("other", "launch", "2026-12-12T10:00:00Z", "v");
        uses.granted = true;
        store.state.events.extend((0..KEPT_GRANT_USES).map(|_| uses.clone()));
        assert_eq!(store.request_record_from().as_deref(), Some("2026-12-12T10:00:00Z"));
    }
}
