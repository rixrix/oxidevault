//! Vault-level settings a user can change: name, recycle bin, history limits, key derivation.
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]

use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::Times;

use crate::error::VaultError;
use crate::groups;
use crate::kdf_limit::{MAX_AES_ROUNDS, MAX_ARGON2_WORK_BYTES};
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

/// A weakness in how a vault is protected, for the app to show. Which words to use is the
/// app's business.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultWarning {
    /// The file is KDBX 3.x, an older format with fewer protections.
    Kdbx3Format,
    /// The key derivation is AES-KDF, which is cheap to attack with graphics cards.
    AesKdf,
    /// Argon2 with less memory than KeePassXC's default, or fewer than two passes.
    Argon2BelowDefaults,
}

/// The floor below which Argon2 is reported as weak: 64 MiB, KeePassXC's default memory for a
/// new KDBX 4 vault, and two passes. KeePassXC tunes the pass count to the machine, so a low
/// count with full memory is normal and is not reported.
const WEAK_ARGON2_ITERATIONS_BELOW: u64 = 2;
const WEAK_ARGON2_MEMORY_KIB_BELOW: u64 = 64 * 1024;

// @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
// @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
/// Warnings that follow from a key-derivation choice alone (used live while it is edited).
pub fn kdf_warnings(kdf: &KdfSettings) -> Vec<VaultWarning> {
    match *kdf {
        KdfSettings::AesKdf { .. } => vec![VaultWarning::AesKdf],
        KdfSettings::Argon2d {
            iterations, memory_kib, ..
        }
        | KdfSettings::Argon2id {
            iterations, memory_kib, ..
        } if iterations < WEAK_ARGON2_ITERATIONS_BELOW || memory_kib < WEAK_ARGON2_MEMORY_KIB_BELOW => {
            vec![VaultWarning::Argon2BelowDefaults]
        }
        _ => Vec::new(),
    }
}

/// All warnings for a vault with this format and key derivation.
pub fn vault_warnings(kdbx3: bool, kdf: &KdfSettings) -> Vec<VaultWarning> {
    let mut warnings = Vec::new();
    if kdbx3 {
        warnings.push(VaultWarning::Kdbx3Format);
    }
    warnings.extend(kdf_warnings(kdf));
    warnings
}

/// Argon2 memory limits, in KiB: 8 MiB to 1 GiB.
const MIN_MEMORY_KIB: u64 = 8 * 1024;
const MAX_MEMORY_KIB: u64 = 1024 * 1024;
const MAX_ARGON2_ITERATIONS: u64 = 10_000;
const MAX_PARALLELISM: u32 = 255;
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

impl KdfSettings {
    // @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
    /// Check a newly chosen cost before measuring it or applying it to a vault.
    pub fn validate(self) -> Result<(), VaultError> {
        write_kdf(self).map(drop)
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
        if memory_kib * 1024 * iterations > MAX_ARGON2_WORK_BYTES {
            return Err(invalid(
                "This memory and iteration combination exceeds the unlock work limit.",
            ));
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
                return Err(invalid("Key derivation needs between 1 and 1,000,000,000 rounds."));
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

// @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
// @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
/// Check and apply new settings. Nothing changes if any value is out of bounds. Returns `false`
/// if the vault already had these settings.
pub(crate) fn apply(vault: &mut Vault, new: &VaultSettings) -> Result<bool, VaultError> {
    let current = read(vault);
    if current == *new {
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
    let kdf = (current.kdf != new.kdf).then(|| write_kdf(new.kdf)).transpose()?;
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
    if let Some(kdf) = kdf {
        vault.db.config.kdf_config = kdf;
    }
    vault.dirty = true;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB_KIB: u64 = 1024;

    fn argon2d(iterations: u64, memory_mib: u64) -> KdfSettings {
        KdfSettings::Argon2d {
            iterations,
            memory_kib: memory_mib * MIB_KIB,
            parallelism: 2,
        }
    }

    #[test]
    fn kdbx3_is_reported() {
        assert_eq!(vault_warnings(true, &argon2d(10, 64)), vec![VaultWarning::Kdbx3Format]);
        assert!(vault_warnings(false, &argon2d(10, 64)).is_empty());
    }

    #[test]
    fn aes_kdf_is_reported_at_any_round_count() {
        for rounds in [1, 60_000, 100_000_000] {
            assert_eq!(
                kdf_warnings(&KdfSettings::AesKdf { rounds }),
                vec![VaultWarning::AesKdf]
            );
        }
        assert_eq!(
            vault_warnings(true, &KdfSettings::AesKdf { rounds: 6000 }),
            vec![VaultWarning::Kdbx3Format, VaultWarning::AesKdf]
        );
    }

    #[test]
    fn argon2_below_the_defaults_is_reported() {
        for weak in [argon2d(1, 64), argon2d(10, 63), argon2d(2, 8), argon2d(1, 1024 * 8)] {
            assert_eq!(kdf_warnings(&weak), vec![VaultWarning::Argon2BelowDefaults], "{weak:?}");
        }
        let id = KdfSettings::Argon2id {
            iterations: 2,
            memory_kib: 19 * MIB_KIB,
            parallelism: 1,
        };
        assert_eq!(kdf_warnings(&id), vec![VaultWarning::Argon2BelowDefaults]);
    }

    #[test]
    fn argon2_at_or_above_the_defaults_is_not_reported() {
        for ok in [argon2d(2, 64), argon2d(10, 64), argon2d(12, 256), argon2d(40, 1024)] {
            assert!(kdf_warnings(&ok).is_empty(), "{ok:?}");
        }
    }
}
