//! Owner-private, bounded journal for pair digests, bindings and delivery receipts.
//! Each complete, synced line is a versioned state transaction. Compaction replaces the
//! file atomically. Raw pair credentials and vault fields never belong in this store.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use oxidevault_access::protocol::Role;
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
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    pub id: String,
    pub vault_path: PathBuf,
    pub vault_root: String,
    pub project: PathBuf,
    pub alias: String,
    pub purpose: BindingPurpose,
    pub entry: String,
    pub field: String,
    pub destination: Option<(u64, u64)>,
}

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
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    version: u8,
    pub pairs: Vec<Pair>,
    pub bindings: Vec<Binding>,
    events: Vec<Event>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 1,
            pairs: vec![],
            bindings: vec![],
            events: vec![],
        }
    }
}

pub(super) struct Store {
    pub vault: String,
    path: PathBuf,
    pub state: State,
    writable: bool,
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
    pub(super) fn open(root: &Path) -> io::Result<Self> {
        let path = root.join("policy.log");
        let mut state = State::default();
        if let Ok(meta) = path.symlink_metadata()
            && (!meta.is_file()
                || meta.permissions().mode() & 0o077 != 0
                || meta.len() > ROTATE_BYTES + MAX_LINE as u64 + 1)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let file = open_log(&path, true)?;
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

    fn update(&mut self, update: impl FnOnce(&mut State)) -> io::Result<()> {
        if !self.writable {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut next = self.state.clone();
        update(&mut next);
        while next.events.iter().filter(|e| e.outcome != "intent").count() > 500 {
            if let Some(index) = next.events.iter().position(|e| e.outcome != "intent") {
                next.events.remove(index);
            }
        }
        let mut frame = serde_json::to_vec(&next).map_err(|_| io::ErrorKind::InvalidData)?;
        if frame.len() > MAX_LINE {
            return Err(io::ErrorKind::InvalidData.into());
        }
        frame.push(b'\n');
        self.writable = false;
        let mut file = open_log(&self.path, false)?;
        if file.metadata()?.len() + frame.len() as u64 > ROTATE_BYTES {
            let parent = self.path.parent().ok_or(io::ErrorKind::InvalidInput)?;
            let mut temp = tempfile::NamedTempFile::new_in(parent)?;
            temp.write_all(&frame)?;
            temp.as_file().sync_all()?;
            temp.persist(&self.path)?;
            File::open(parent)?.sync_all()?;
        } else {
            file.write_all(&frame)?;
            file.sync_all()?;
        }
        self.state = next;
        self.writable = true;
        Ok(())
    }

    pub(super) fn add_pair(&mut self, role: Role, label: &str, token: &str) -> io::Result<String> {
        if self.state.pairs.len() >= 32 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let id = super::random_id();
        let pair = Pair {
            id: id.clone(),
            role,
            digest: Sha256::digest(token.as_bytes()).into(),
            label: label.into(),
        };
        self.update(|s| s.pairs.push(pair))?;
        Ok(id)
    }

    pub(super) fn writable(&self) -> bool {
        self.writable
    }

    pub(super) fn authenticate(&self, role: Role, token: &str) -> Option<String> {
        let digest: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        self.state
            .pairs
            .iter()
            .find(|p| p.role == role && p.digest == digest)
            .map(|p| p.id.clone())
    }

    pub(super) fn bind(&mut self, b: Binding) -> io::Result<()> {
        if self.state.bindings.len() >= 512
            && !self.state.bindings.iter().any(|old| {
                old.id == b.id
                    || (old.vault_path == b.vault_path
                        && old.vault_root == b.vault_root
                        && old.project == b.project
                        && old.alias == b.alias
                        && old.purpose.same_kind(&b.purpose))
            })
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.update(|s| {
            s.bindings.retain(|old| {
                !(old.vault_path == b.vault_path
                    && old.vault_root == b.vault_root
                    && old.project == b.project
                    && old.alias == b.alias
                    && old.purpose.same_kind(&b.purpose))
            });
            s.bindings.push(b);
        })
    }

    pub(super) fn revoke(&mut self, id: &str) -> io::Result<()> {
        self.update(|s| {
            s.bindings.retain(|b| b.id != id);
            s.pairs.retain(|p| p.id != id);
        })
    }

    pub(super) fn intent(&mut self, peer: &str, operation: &str, binding_ids: Vec<String>) -> io::Result<String> {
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
        };
        self.update(|s| s.events.push(event))?;
        Ok(id)
    }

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

    pub(super) fn history(&self) -> Vec<String> {
        self.state
            .events
            .iter()
            .rev()
            .filter(|e| e.vault == self.vault)
            .map(|e| {
                format!(
                    "{} · {} · {} · {}{}",
                    e.utc,
                    e.peer.chars().take(8).collect::<String>(),
                    e.operation,
                    e.outcome,
                    e.receipt.as_deref().map(|r| format!(" ({r})")).unwrap_or_default()
                )
            })
            .collect()
    }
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
        let event = store.intent(&id, "launch", vec![]).unwrap();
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
        store.intent("peer", "fill", vec![]).unwrap();
        let old = root.path().join("saved");
        fs::rename(&store.path, &old).unwrap();
        std::os::unix::fs::symlink(&old, &store.path).unwrap();
        assert!(store.intent("peer", "launch", vec![]).is_err());
        assert!(!store.writable());
        assert!(Store::open(root.path()).is_err());
        assert!(!fs::read_to_string(old).unwrap().contains("launch"));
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
        let opened = Store::open(root.path()).unwrap();
        assert_eq!(opened.state.events.len(), 500);
    }
}
