//! Entry operations.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-4] [FR-6] [DES-API]

use chrono::NaiveDateTime;
use keepass::db::{EntryRef, Value, fields};
use zeroize::Zeroizing;

use crate::error::VaultError;
use crate::model::*;
use crate::totp;
use crate::vault::Vault;

/// Attribute names KeePassXC uses for TOTP and passkeys.
const OTP_FIELDS: &[&str] = &["otp", "TOTP Seed", "TimeOtp-Secret", "TimeOtp-Secret-Base32", "TimeOtp-Secret-Hex", "TimeOtp-Secret-Base64"];
const PASSKEY_FIELD: &str = "KPEX_PASSKEY_PRIVATE_KEY_PEM";
pub(crate) const STANDARD_FIELDS: &[&str] =
    &[fields::TITLE, fields::USERNAME, fields::PASSWORD, fields::URL, fields::NOTES];

pub(crate) fn to_timestamp(t: NaiveDateTime) -> Timestamp {
    t.and_utc().timestamp()
}

pub(crate) fn from_timestamp(t: Timestamp) -> Option<NaiveDateTime> {
    chrono::DateTime::from_timestamp(t, 0).map(|d| d.naive_utc())
}

pub(crate) fn summary(entry: &EntryRef<'_>) -> EntrySummary {
    let mut group_path = Vec::new();
    let db = entry.database();
    let mut id = entry.parent().id();
    while let Some(group) = db.group(id) {
        let Some(parent) = group.parent() else { break };
        group_path.push(group.name.clone());
        id = parent.id();
    }
    group_path.reverse();
    EntrySummary {
        id: entry.id(),
        title: entry.get_title().unwrap_or_default().to_string(),
        username: entry.get_username().unwrap_or_default().to_string(),
        url: entry.get_url().unwrap_or_default().to_string(),
        group_path,
        tags: entry.tags.clone(),
    }
}

pub(crate) fn detail(vault: &Vault, id: EntryId) -> Option<EntryDetail> {
    let entry = vault.db.entry(id)?;
    let mut custom_fields: Vec<CustomField> = entry
        .fields
        .iter()
        .filter(|(k, _)| !STANDARD_FIELDS.contains(&k.as_str()))
        .map(|(k, v)| CustomField { name: k.clone(), value: Zeroizing::new(v.get().clone()), protected: v.is_protected() })
        .collect();
    custom_fields.sort_by(|a, b| a.name.cmp(&b.name));
    let mut attachments: Vec<AttachmentInfo> = entry
        .attachments_named()
        .map(|(name, a)| AttachmentInfo { name: name.to_string(), size: a.data.get().len() })
        .collect();
    attachments.sort_by(|a, b| a.name.cmp(&b.name));
    Some(EntryDetail {
        summary: summary(&entry),
        password: Zeroizing::new(entry.get_password().unwrap_or_default().to_string()),
        notes: entry.get(fields::NOTES).unwrap_or_default().to_string(),
        expires: (entry.times.expires == Some(true)).then(|| to_timestamp(entry.times.expiry)),
        history_len: entry.history.as_ref().map_or(0, |h| h.get_entries().len()),
        has_totp: OTP_FIELDS.iter().any(|f| entry.fields.contains_key(*f)),
        totp: totp::info(vault, id),
        has_passkey: entry.fields.contains_key(PASSKEY_FIELD),
        modified: entry.times.last_modification.map(to_timestamp),
        custom_fields,
        attachments,
    })
}

fn validate(edit: &EntryEdit) -> Result<(), VaultError> {
    let mut seen = std::collections::HashSet::new();
    for field in &edit.custom_fields {
        let name = field.name.as_str();
        if name.trim().is_empty() {
            return Err(VaultError::InvalidOperation("A custom field needs a name.".into()));
        }
        if STANDARD_FIELDS.contains(&name) || !seen.insert(name) {
            return Err(VaultError::InvalidOperation(format!("There is already a field named \"{name}\".")));
        }
    }
    Ok(())
}

/// Replace the entry's editable data. The previous version goes into the entry's history and
/// the modification time is updated, as KeePassXC does. Returns `false` if nothing differed.
pub(crate) fn update(vault: &mut Vault, id: EntryId, edit: &EntryEdit) -> Result<bool, VaultError> {
    validate(edit)?;
    let current = detail(vault, id).ok_or(VaultError::EntryNotFound)?;
    let before = EntryEdit::from(&current);
    let same = before.title == edit.title
        && before.username == edit.username
        && before.password == edit.password
        && before.url == edit.url
        && before.notes == edit.notes
        && before.custom_fields == edit.custom_fields
        && before.tags == edit.tags
        && before.expires == edit.expires;
    if same {
        return Ok(false);
    }

    let entry = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?;
    // Standard fields: only touch what changed; keep each field's protection (passwords always protected).
    let standard: [(&str, &str, &str); 5] = [
        (fields::TITLE, &before.title, &edit.title),
        (fields::USERNAME, &before.username, &edit.username),
        (fields::PASSWORD, &before.password, &edit.password),
        (fields::URL, &before.url, &edit.url),
        (fields::NOTES, &before.notes, &edit.notes),
    ];
    let mut sets: Vec<(String, String, bool)> = standard
        .into_iter()
        .filter(|(_, old, new)| old != new)
        .map(|(name, _, new)| {
            let protect = name == fields::PASSWORD || entry.fields.get(name).is_some_and(|v| v.is_protected());
            (name.to_string(), new.to_string(), protect)
        })
        .collect();
    for field in &edit.custom_fields {
        if !before.custom_fields.contains(field) {
            sets.push((field.name.clone(), field.value.to_string(), field.protected));
        }
    }
    let removed: Vec<String> = before
        .custom_fields
        .iter()
        .filter(|f| !edit.custom_fields.iter().any(|e| e.name == f.name))
        .map(|f| f.name.clone())
        .collect();
    let expiry = edit.expires.and_then(from_timestamp);

    let mut entry = vault.db.entry_mut(id).ok_or(VaultError::EntryNotFound)?;
    entry.track_changes().edit(|e| {
        for (name, value, protect) in sets {
            let value = if protect { Value::protected(value) } else { Value::unprotected(value) };
            e.set(name, value);
        }
        let mut e = e.as_mut();
        for name in &removed {
            e.fields.remove(name);
        }
        if before.tags != edit.tags {
            e.tags = edit.tags.clone();
        }
        if before.expires != edit.expires {
            match expiry {
                Some(when) => {
                    e.times.expires = Some(true);
                    e.times.expiry = when;
                }
                None => e.times.expires = Some(false),
            }
        }
    });
    vault.dirty = true;
    Ok(true)
}

pub(crate) fn create(_vault: &mut Vault, _group: GroupId, _edit: &EntryEdit) -> Result<EntryId, VaultError> {
    Err(VaultError::NotImplemented("creating entries"))
}

pub(crate) fn duplicate(_vault: &mut Vault, _id: EntryId) -> Result<EntryId, VaultError> {
    Err(VaultError::NotImplemented("duplicating entries"))
}

pub(crate) fn move_to(_vault: &mut Vault, _id: EntryId, _to: GroupId) -> Result<bool, VaultError> {
    Err(VaultError::NotImplemented("moving entries"))
}

pub(crate) fn delete(_vault: &mut Vault, _id: EntryId) -> Result<bool, VaultError> {
    Err(VaultError::NotImplemented("deleting entries"))
}

pub(crate) fn restore(_vault: &mut Vault, _id: EntryId) -> Result<bool, VaultError> {
    Err(VaultError::NotImplemented("restoring entries"))
}
