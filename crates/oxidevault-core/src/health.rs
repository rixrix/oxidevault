//! Read-only password health analysis for an unlocked vault.
//! @see docs/specs/150-vault-health/spec.md [FR-1] [NFR-1]
//! @see docs/specs/150-vault-health/design.md [DES-OVR]

use std::collections::HashMap;

use keepass::db::EntryRef;
use zxcvbn::Score;

use crate::SecretString;
use crate::entries;
use crate::groups;
use crate::model::{EntryId, Timestamp};
use crate::search;
use crate::vault::Vault;

/// An affected entry, with just the metadata needed to identify and open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthEntry {
    pub id: EntryId,
    pub title: String,
    pub group_path: Vec<String>,
    pub expires: Option<Timestamp>,
}

/// Password findings. An entry can appear in both lists.
#[derive(Debug, Default)]
pub struct HealthReport {
    pub reused: Vec<HealthEntry>,
    pub weak: Vec<HealthEntry>,
    pub expired: Vec<HealthEntry>,
    /// Entries with an enabled expiry and included in health checks.
    pub dated: usize,
    pub statistics: VaultStatistics,
    /// Entries with a nonempty password considered for reuse.
    pub checked: usize,
    /// Candidates beyond the estimator's supported length.
    pub unscored: usize,
}

/// Aggregate counts for the current vault, outside the recycle bin.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct VaultStatistics {
    pub entries: usize,
    /// Groups below the root, including empty groups.
    pub groups: usize,
    /// Exact distinct nonempty passwords among entries included in password health.
    pub distinct_passwords: usize,
    pub entries_with_passkeys: usize,
}

/// An opaque input for running the strength analysis off the UI thread.
pub struct HealthScan {
    report: HealthReport,
    candidates: Vec<(HealthEntry, SecretString)>,
}

// The estimator looks at only the first 100 characters. Do not rate a truncated password.
const MAX_SCORED_CHARS: usize = 100;

impl HealthScan {
    // @see docs/specs/150-vault-health/spec.md [FR-1]
    // @see docs/specs/150-vault-health/design.md [DES-OVR]
    pub(crate) fn new(vault: &Vault, as_of: Timestamp) -> Self {
        let active = active_entries(vault);
        let (reused, distinct_passwords) = password_reuse(&active);
        let mut report = HealthReport {
            reused,
            statistics: VaultStatistics {
                entries: active.len(),
                groups: groups::active_group_count(vault),
                distinct_passwords,
                entries_with_passkeys: active.iter().filter(|entry| entries::has_passkey(entry)).count(),
            },
            ..HealthReport::default()
        };
        let mut candidates = Vec::new();
        for entry in active.iter().filter(|entry| entry.quality_check) {
            if let Some(expiry) = entries::expiry(entry) {
                report.dated += 1;
                if expiry <= as_of {
                    report.expired.push(finding(entry));
                }
            }
            if let Some(password) = entry.get_password().filter(|value| !value.is_empty()) {
                report.checked += 1;
                if password.chars().nth(MAX_SCORED_CHARS).is_some() {
                    report.unscored += 1;
                } else {
                    candidates.push((finding(entry), SecretString::new(password.to_owned())));
                }
            }
        }
        report.expired.sort_by_key(|entry| entry.expires);
        Self { report, candidates }
    }

    // @see docs/specs/150-vault-health/spec.md [FR-2]
    // @see docs/specs/150-vault-health/design.md [DES-SCORE]
    /// Analyze candidates, dropping any remaining secrets if the caller cancels.
    pub fn finish(mut self, cancelled: impl Fn() -> bool) -> Option<HealthReport> {
        let mut estimates = HashMap::new();
        for (entry, password) in &self.candidates {
            if cancelled() {
                return None;
            }
            if *estimates
                .entry(password.as_str())
                .or_insert_with(|| scores_weak(password))
            {
                self.report.weak.push(entry.clone());
            }
        }
        (!cancelled()).then_some(self.report)
    }
}

fn scores_weak(password: &str) -> bool {
    matches!(zxcvbn::zxcvbn(password, &[]).score(), Score::Zero | Score::One)
}

// @see docs/specs/150-vault-health/spec.md [FR-2]
// @see docs/specs/150-vault-health/design.md [DES-SCORE]
/// True if the health report would list this password as weak: a nonempty password of at most 100
/// characters that the estimator scores 0 or 1. Longer passwords are not rated, as in the report.
/// Lets the entry view mark one entry without scanning the vault.
pub fn is_weak_password(password: &str) -> bool {
    !password.is_empty() && password.chars().nth(MAX_SCORED_CHARS).is_none() && scores_weak(password)
}

fn active_entries(vault: &Vault) -> Vec<EntryRef<'_>> {
    search::active_ids(vault)
        .into_iter()
        .filter_map(|id| vault.db.entry(id))
        .collect()
}

fn finding(entry: &EntryRef<'_>) -> HealthEntry {
    let summary = entries::summary(entry);
    HealthEntry {
        id: summary.id,
        title: summary.title,
        group_path: summary.group_path,
        expires: entries::expiry(entry),
    }
}

// @see docs/specs/150-vault-health/spec.md [FR-1]
// @see docs/specs/150-vault-health/design.md [DES-OVR]
/// Find reused passwords and count distinct passwords using the same scope and comparison.
fn password_reuse(active: &[EntryRef<'_>]) -> (Vec<HealthEntry>, usize) {
    let passwords = active.iter().filter(|entry| entry.quality_check).filter_map(|entry| {
        let password = entry.get_password().filter(|value| !value.is_empty())?;
        Some((entry, password))
    });
    let mut counts = HashMap::new();
    for (_, password) in passwords.clone() {
        *counts.entry(password).or_insert(0) += 1;
    }
    let reused = passwords
        .filter(|(_, password)| counts.get(password).is_some_and(|&count| count > 1))
        .map(|(entry, _)| finding(entry))
        .collect();
    (reused, counts.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Credentials, EntryEdit};
    use crate::{SecretString, groups};

    // @see docs/specs/150-vault-health/spec.md [FR-2]
    // @see docs/specs/150-vault-health/design.md [DES-SCORE]
    #[test]
    fn one_password_is_rated_by_the_rule_the_report_uses() {
        assert!(is_weak_password("password123"));
        assert!(!is_weak_password("jFg!qM32N*e!4GwAXy@uZnd7"));
        assert!(!is_weak_password(""), "an empty password is not rated");
        assert!(
            !is_weak_password(&"a".repeat(101)),
            "beyond the estimator's limit is not rated"
        );
    }

    // @see docs/specs/150-vault-health/spec.md [FR-1]
    // @see docs/specs/150-vault-health/design.md [DES-OVR]
    #[test]
    fn reuse_reports_each_eligible_entry_and_leaves_the_vault_unchanged() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("health.kdbx");
        let credentials = || Credentials::password(SecretString::new("synthetic-master-password".into()));
        let mut vault = Vault::create(&path, credentials(), "Vault health").expect("create");
        let root = vault.db.root().id();
        let work = groups::create(&mut vault, root, "Work").expect("group");
        groups::create(&mut vault, work, "Empty group").expect("nested group");
        let mut add = |group, title: &str, password: &str| {
            entries::create(
                &mut vault,
                group,
                &EntryEdit {
                    title: title.into(),
                    password: SecretString::new(password.into()),
                    ..EntryEdit::default()
                },
            )
            .expect("entry")
        };
        let first = add(root, "First", "shared");
        let second = add(work, "Second", "shared");
        let weak = add(work, "Predictable", "password123");
        let strong = add(work, "Unpredictable", "jFg!qM32N*e!4GwAXy@uZnd7");
        let long = add(work, "Beyond limit", &"a".repeat(101));
        add(work, "Different case", "Shared");
        add(work, "Extra whitespace", "shared ");
        add(root, "Empty one", "");
        add(work, "Empty two", "");
        let excluded = add(root, "Excluded", "shared");
        let recycled = add(work, "Recycled", "shared");
        vault.db.entry_mut(excluded).expect("entry").quality_check = false;
        for id in [excluded, recycled] {
            vault.db.entry_mut(id).expect("entry").set(
                "KPEX_PASSKEY_PRIVATE_KEY_PEM",
                keepass::db::Value::protected("synthetic-passkey-marker"),
            );
        }
        entries::delete(&mut vault, recycled).expect("recycle");
        let recycle_bin = vault.db.recycle_bin().expect("bin").id();
        groups::create(&mut vault, recycle_bin, "Recycled group").expect("recycled group");
        assert!(groups::in_recycle_bin(
            &vault,
            vault.db.entry(recycled).expect("entry").parent().id()
        ));
        vault.save().expect("save");

        let mut vault = Vault::unlock_with(&path, credentials()).expect("unlock");
        let result = HealthScan::new(&vault, 0).finish(|| false).expect("report");
        let report = result.reused;
        assert_eq!(report.len(), 2);
        assert_eq!(report[0].id, first);
        assert_eq!(report[1].id, second);
        assert_eq!(report[1].group_path, ["Work"]);
        assert!(result.weak.iter().any(|row| row.id == first));
        assert!(result.weak.iter().any(|row| row.id == weak));
        assert!(
            !result
                .weak
                .iter()
                .any(|row| [strong, long, excluded, recycled].contains(&row.id))
        );
        // The single-entry rule agrees with the report for every entry it rates.
        for (id, password, listed) in [
            (first, "shared", true),
            (weak, "password123", true),
            (strong, "jFg!qM32N*e!4GwAXy@uZnd7", false),
            (long, &"a".repeat(101)[..], false),
        ] {
            assert_eq!(is_weak_password(password), listed);
            assert_eq!(result.weak.iter().any(|row| row.id == id), listed);
        }
        assert_eq!(result.unscored, 1);
        assert_eq!(result.checked, 7);
        assert_eq!(
            result.statistics,
            VaultStatistics {
                entries: 10,
                groups: 2,
                distinct_passwords: 6,
                entries_with_passkeys: 1,
            }
        );
        assert!(HealthScan::new(&vault, 0).finish(|| true).is_none());
        assert!(!vault.is_dirty());

        let mut edit = EntryEdit::from(&entries::detail(&vault, second).expect("detail"));
        edit.password = SecretString::new("changed-password".into());
        entries::update(&mut vault, second, &edit).expect("update");
        assert!(
            password_reuse(&active_entries(&vault)).0.is_empty(),
            "entry history is excluded"
        );
        assert!(vault.is_dirty(), "the report did not clear unsaved changes");
    }

    // @see docs/specs/150-vault-health/spec.md [FR-3]
    // @see docs/specs/150-vault-health/design.md [DES-OVR]
    #[test]
    fn expiry_checks_enabled_dates_and_persists_exclusions_across_reopen() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("expiry.kdbx");
        let credentials = || Credentials::password(SecretString::new("synthetic-master-password".into()));
        let mut vault = Vault::create(&path, credentials(), "Expiry").expect("create");
        let root = vault.db.root().id();
        let now = 1_800_000_000;
        let mut add = |title, expires, exclude_from_health| {
            entries::create(
                &mut vault,
                root,
                &EntryEdit {
                    title: String::from(title),
                    expires,
                    exclude_from_health,
                    ..EntryEdit::default()
                },
            )
            .expect("create entry")
        };
        let boundary = add("At the cutoff", Some(now), false);
        let old = add("Already expired", Some(now - 60), false);
        add("Still valid", Some(now + 1), false);
        add("Excluded", Some(now - 120), true);
        let disabled = add("Disabled expiry", Some(now - 180), false);
        let recycled = add("Recycled", Some(now - 240), false);
        vault.db.entry_mut(disabled).expect("entry").times.expires = Some(false);
        entries::delete(&mut vault, recycled).expect("recycle");
        let scan = |vault: &Vault| HealthScan::new(vault, now).finish(|| false).expect("report");
        let report = scan(&vault);
        assert_eq!(report.dated, 3);
        assert_eq!(
            report.expired.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            [old, boundary]
        );
        assert_eq!(report.expired[0].expires, Some(now - 60));

        let mut edit = EntryEdit::from(&entries::detail(&vault, old).expect("entry"));
        edit.exclude_from_health = true;
        assert!(entries::update(&mut vault, old, &edit).expect("exclude entry"));
        assert!(!entries::update(&mut vault, old, &edit).expect("no-op"));
        vault.save().expect("save");
        let mut reopened = Vault::unlock_with(&path, credentials()).expect("unlock");
        assert!(!reopened.is_dirty());
        assert!(entries::detail(&reopened, old).expect("entry").exclude_from_health);
        assert_eq!(
            scan(&reopened).expired.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            [boundary]
        );

        edit.exclude_from_health = false;
        assert!(entries::update(&mut reopened, old, &edit).expect("include entry"));
        assert_eq!(
            scan(&reopened).expired.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            [old, boundary]
        );
    }
}
