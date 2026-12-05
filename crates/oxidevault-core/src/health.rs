//! Read-only password health analysis for an unlocked vault.

use std::collections::HashMap;

use keepass::db::EntryRef;
use zxcvbn::Score;

use crate::SecretString;
use crate::entries;
use crate::model::EntryId;
use crate::search;
use crate::vault::Vault;

/// An affected entry, with just the metadata needed to identify and open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthEntry {
    pub id: EntryId,
    pub title: String,
    pub group_path: Vec<String>,
}

/// Password findings. An entry can appear in both lists.
#[derive(Debug, Default)]
pub struct HealthReport {
    pub reused: Vec<HealthEntry>,
    pub weak: Vec<HealthEntry>,
    /// Entries with a nonempty password considered for reuse.
    pub checked: usize,
    /// Candidates beyond the estimator's supported length.
    pub unscored: usize,
}

/// An opaque input for running the strength analysis off the UI thread.
pub struct HealthScan {
    report: HealthReport,
    candidates: Vec<(HealthEntry, SecretString)>,
}

// The estimator looks at only the first 100 characters. Do not rate a truncated password.
const MAX_SCORED_CHARS: usize = 100;

impl HealthScan {
    pub(crate) fn new(vault: &Vault) -> Self {
        let active = eligible_entries(vault);
        let mut report = HealthReport {
            reused: reused_passwords(&active),
            ..HealthReport::default()
        };
        let mut candidates = Vec::new();
        for entry in &active {
            if let Some(password) = entry.get_password().filter(|value| !value.is_empty()) {
                report.checked += 1;
                if password.chars().nth(MAX_SCORED_CHARS).is_some() {
                    report.unscored += 1;
                } else {
                    candidates.push((finding(entry), SecretString::new(password.to_owned())));
                }
            }
        }
        Self { report, candidates }
    }

    /// Analyze candidates, dropping any remaining secrets if the caller cancels.
    pub fn finish(mut self, cancelled: impl Fn() -> bool) -> Option<HealthReport> {
        let mut estimates = HashMap::new();
        for (entry, password) in &self.candidates {
            if cancelled() {
                return None;
            }
            if *estimates
                .entry(password.as_str())
                .or_insert_with(|| matches!(zxcvbn::zxcvbn(password, &[]).score(), Score::Zero | Score::One))
            {
                self.report.weak.push(entry.clone());
            }
        }
        (!cancelled()).then_some(self.report)
    }
}

fn eligible_entries(vault: &Vault) -> Vec<EntryRef<'_>> {
    search::active_ids(vault)
        .into_iter()
        .filter_map(|id| vault.db.entry(id))
        .filter(|entry| entry.quality_check)
        .collect()
}

fn finding(entry: &EntryRef<'_>) -> HealthEntry {
    let summary = entries::summary(entry);
    HealthEntry {
        id: summary.id,
        title: summary.title,
        group_path: summary.group_path,
    }
}

/// Find entries that share an exact, nonempty password with another eligible entry.
fn reused_passwords(active: &[EntryRef<'_>]) -> Vec<HealthEntry> {
    let passwords = active.iter().filter_map(|entry| {
        let password = entry.get_password().filter(|value| !value.is_empty())?;
        Some((entry, password))
    });
    let mut counts = HashMap::new();
    for (_, password) in passwords.clone() {
        *counts.entry(password).or_insert(0) += 1;
    }
    passwords
        .filter(|(_, password)| counts.get(password).is_some_and(|&count| count > 1))
        .map(|(entry, _)| finding(entry))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Credentials, EntryEdit};
    use crate::{SecretString, groups};

    #[test]
    fn reuse_reports_each_eligible_entry_and_leaves_the_vault_unchanged() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("health.kdbx");
        let credentials = || Credentials::password(SecretString::new("synthetic-master-password".into()));
        let mut vault = Vault::create(&path, credentials(), "Vault health").expect("create");
        let root = vault.db.root().id();
        let work = groups::create(&mut vault, root, "Work").expect("group");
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
        entries::delete(&mut vault, recycled).expect("recycle");
        assert!(groups::in_recycle_bin(
            &vault,
            vault.db.entry(recycled).expect("entry").parent().id()
        ));
        vault.save().expect("save");

        let mut vault = Vault::unlock_with(&path, credentials()).expect("unlock");
        let result = HealthScan::new(&vault).finish(|| false).expect("report");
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
        assert_eq!(result.unscored, 1);
        assert_eq!(result.checked, 7);
        assert!(HealthScan::new(&vault).finish(|| true).is_none());
        assert!(!vault.is_dirty());

        let mut edit = EntryEdit::from(&entries::detail(&vault, second).expect("detail"));
        edit.password = SecretString::new("changed-password".into());
        entries::update(&mut vault, second, &edit).expect("update");
        assert!(
            reused_passwords(&eligible_entries(&vault)).is_empty(),
            "entry history is excluded"
        );
        assert!(vault.is_dirty(), "the report did not clear unsaved changes");
    }
}
