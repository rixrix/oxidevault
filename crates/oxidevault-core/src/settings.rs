//! Vault-level settings a user can change: name, recycle bin, history limits, key derivation.
//!
//! @see docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md [FR-5] [FR-6] [DES-API]

use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::Times;

use crate::error::VaultError;
use crate::groups;
use crate::vault::Vault;

/// Key-derivation function and its cost. Changes take effect at the next save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KdfSettings {
    AesKdf {
        rounds: u64,
    },
    Argon2d {
        iterations: u64,
        memory_kib: u64,
        parallelism: u32,
    },
    Argon2id {
        iterations: u64,
        memory_kib: u64,
        parallelism: u32,
    },
}

/// Settings stored in the vault itself. `None` for a history limit means unlimited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultSettings {
    pub name: String,
    pub description: String,
    pub recycle_bin_enabled: bool,
    pub history_max_items: Option<u32>,
    pub history_max_size: Option<u64>,
    pub kdf: KdfSettings,
}

/// Argon2 memory limits, in KiB: 8 MiB to 1 GiB.
const MIN_MEMORY_KIB: u64 = 8 * 1024;
const MAX_MEMORY_KIB: u64 = 1024 * 1024;
const MAX_ARGON2_ITERATIONS: u64 = 10_000;
const MAX_PARALLELISM: u32 = 255;
const MAX_AES_ROUNDS: u64 = 1_000_000_000;
/// Both history limits are stored as 32-bit integers by KeePass-compatible apps.
const MAX_HISTORY: u64 = i32::MAX as u64;

fn invalid(message: &str) -> VaultError {
    VaultError::InvalidOperation(message.into())
}

fn read_kdf(config: &KdfConfig) -> KdfSettings {
    match config {
        KdfConfig::Argon2 {
            iterations,
            memory,
            parallelism,
            ..
        } => KdfSettings::Argon2d {
            iterations: *iterations,
            memory_kib: memory / 1024,
            parallelism: *parallelism,
        },
        KdfConfig::Argon2id {
            iterations,
            memory,
            parallelism,
            ..
        } => KdfSettings::Argon2id {
            iterations: *iterations,
            memory_kib: memory / 1024,
            parallelism: *parallelism,
        },
        KdfConfig::Aes { rounds } => KdfSettings::AesKdf { rounds: *rounds },
        // `KdfConfig` is non-exhaustive; a future variant is shown as the cheapest known one.
        _ => KdfSettings::AesKdf { rounds: 0 },
    }
}

/// Build the library's KDF config, keeping the Argon2 version it writes by default.
fn write_kdf(kdf: KdfSettings) -> Result<KdfConfig, VaultError> {
    let argon2 = |iterations: u64, memory_kib: u64, parallelism: u32| {
        if !(1..=MAX_ARGON2_ITERATIONS).contains(&iterations) {
            return Err(invalid("Key derivation needs between 1 and 10,000 iterations."));
        }
        if !(MIN_MEMORY_KIB..=MAX_MEMORY_KIB).contains(&memory_kib) {
            return Err(invalid("Key derivation memory must be between 8 MiB and 1 GiB."));
        }
        if !(1..=MAX_PARALLELISM).contains(&parallelism) {
            return Err(invalid("Key derivation needs between 1 and 255 threads."));
        }
        Ok(())
    };
    let (KdfConfig::Argon2 { version, .. } | KdfConfig::Argon2id { version, .. }) =
        DatabaseConfig::default().kdf_config
    else {
        return Err(invalid("Couldn't set the key derivation."));
    };
    Ok(match kdf {
        KdfSettings::AesKdf { rounds } => {
            if !(1..=MAX_AES_ROUNDS).contains(&rounds) {
                return Err(invalid("Key derivation needs at least 1 round."));
            }
            KdfConfig::Aes { rounds }
        }
        KdfSettings::Argon2d {
            iterations,
            memory_kib,
            parallelism,
        } => {
            argon2(iterations, memory_kib, parallelism)?;
            KdfConfig::Argon2 {
                iterations,
                memory: memory_kib * 1024,
                parallelism,
                version,
            }
        }
        KdfSettings::Argon2id {
            iterations,
            memory_kib,
            parallelism,
        } => {
            argon2(iterations, memory_kib, parallelism)?;
            KdfConfig::Argon2id {
                iterations,
                memory: memory_kib * 1024,
                parallelism,
                version,
            }
        }
    })
}

/// Negative values mean "no limit" in the file.
fn limit<T: TryFrom<i64>>(stored: Option<isize>) -> Option<T> {
    stored.filter(|n| *n >= 0).and_then(|n| T::try_from(n as i64).ok())
}

pub(crate) fn read(vault: &Vault) -> VaultSettings {
    let meta = &vault.db.meta;
    VaultSettings {
        name: vault.name(),
        description: meta.database_description.clone().unwrap_or_default(),
        recycle_bin_enabled: groups::bin_enabled(vault),
        history_max_items: limit(meta.history_max_items),
        history_max_size: limit(meta.history_max_size),
        kdf: read_kdf(&vault.db.config.kdf_config),
    }
}

/// Check and apply new settings. Nothing changes if any value is out of bounds. Returns `false`
/// if the vault already had these settings.
pub(crate) fn apply(vault: &mut Vault, new: &VaultSettings) -> Result<bool, VaultError> {
    if read(vault) == *new {
        return Ok(false);
    }
    let name = new.name.trim();
    if name.is_empty() {
        return Err(invalid("Give the vault a name."));
    }
    if new.history_max_items.is_some_and(|n| u64::from(n) > MAX_HISTORY)
        || new.history_max_size.is_some_and(|n| n > MAX_HISTORY)
    {
        return Err(invalid("A history limit is too large."));
    }
    let kdf = write_kdf(new.kdf)?;

    let current = read(vault);
    let now = Times::now();
    let meta = &mut vault.db.meta;
    if current.name != name {
        meta.database_name = Some(name.to_string());
        meta.database_name_changed = Some(now);
    }
    if current.description != new.description {
        meta.database_description = Some(new.description.clone());
        meta.database_description_changed = Some(now);
    }
    meta.recyclebin_enabled = Some(new.recycle_bin_enabled);
    meta.history_max_items = Some(new.history_max_items.map_or(-1, |n| n as isize));
    meta.history_max_size = Some(new.history_max_size.map_or(-1, |n| n as isize));
    meta.settings_changed = Some(now);
    if current.kdf != new.kdf {
        vault.db.config.kdf_config = kdf;
    }
    vault.dirty = true;
    Ok(true)
}
