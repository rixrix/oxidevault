//! Entry operations.
//! @see docs/specs/120-entries/spec.md [FR-1]
//! @see docs/specs/120-entries/design.md [DES-OVR]

use chrono::NaiveDateTime;
use keepass::db::{EntryRef, Icon, Times, Value, fields};
use zeroize::Zeroizing;

use crate::error::VaultError;
use crate::groups;
use crate::model::{
    AccessCandidate, AccessFieldError, AccessFieldValue, AttachmentInfo, CustomField, EntryDetail, EntryEdit, EntryId,
    EntrySummary, GroupId, Timestamp,
};
use crate::vault::Vault;
use crate::{search, totp};

/// Attribute names KeePassXC uses for TOTP and passkeys.
const OTP_FIELDS: &[&str] = &[
    "otp",
    "TOTP Seed",
    "TimeOtp-Secret",
    "TimeOtp-Secret-Base32",
    "TimeOtp-Secret-Hex",
    "TimeOtp-Secret-Base64",
];
/// Largest single attachment accepted from an import or a one-step create.
pub(crate) const MAX_ATTACHMENT_BYTES: usize = 16 * 1024 * 1024;
const PASSKEY_FIELD: &str = "KPEX_PASSKEY_PRIVATE_KEY_PEM";
pub(crate) const STANDARD_FIELDS: &[&str] = &[
    fields::TITLE,
    fields::USERNAME,
    fields::PASSWORD,
    fields::URL,
    fields::NOTES,
];

pub(crate) fn to_timestamp(t: NaiveDateTime) -> Timestamp {
    t.and_utc().timestamp()
}

pub(crate) fn from_timestamp(t: Timestamp) -> Option<NaiveDateTime> {
    chrono::DateTime::from_timestamp(t, 0).map(|d| d.naive_utc())
}

// @see docs/specs/130-generation-and-totp/spec.md [NFR-1]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
pub(crate) fn has_passkey(entry: &EntryRef<'_>) -> bool {
    entry.fields.contains_key(PASSKEY_FIELD)
}

pub(crate) fn expiry(entry: &EntryRef<'_>) -> Option<Timestamp> {
    (entry.times.expires == Some(true)).then(|| to_timestamp(entry.times.expiry))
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
        has_totp: OTP_FIELDS.iter().any(|f| entry.fields.contains_key(*f)),
        has_passkey: has_passkey(entry),
    }
}

pub(crate) fn access_entry(vault: &Vault, id: EntryId, at: Timestamp) -> Result<EntryRef<'_>, AccessFieldError> {
    let entry = vault.db.entry(id).ok_or(AccessFieldError::EntryMissing)?;
    if groups::in_recycle_bin(vault, entry.parent().id()) {
        return Err(AccessFieldError::Recycled);
    }
    if expiry(&entry).is_some_and(|end| end <= at) {
        return Err(AccessFieldError::Expired);
    }
    Ok(entry)
}

fn selectable_field(name: &str) -> bool {
    // OTP and passkey attributes use the same KDBX string map as ordinary custom fields.
    !name.is_empty()
        && ![fields::TITLE, fields::NOTES, "otp", "TOTP Seed", "TOTP Settings"]
            .iter()
            .any(|reserved| name.eq_ignore_ascii_case(reserved))
        && !["TimeOtp-", "HmacOtp-", "KPEX_PASSKEY_"].iter().any(|prefix| {
            name.get(..prefix.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        })
}

fn access_value<'a>(entry: &'a EntryRef<'_>, name: &str) -> Result<&'a Value<String>, AccessFieldError> {
    if !selectable_field(name) {
        return Err(AccessFieldError::IneligibleField);
    }
    entry.fields.get(name).ok_or(AccessFieldError::FieldMissing)
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
pub(crate) fn access_field_names(vault: &Vault, id: EntryId, at: Timestamp) -> Result<Vec<String>, AccessFieldError> {
    let entry = access_entry(vault, id, at)?;
    let mut names: Vec<_> = entry
        .fields
        .keys()
        .filter(|name| selectable_field(name))
        .cloned()
        .collect();
    names.sort();
    Ok(names)
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
pub(crate) fn check_access_field(
    vault: &Vault,
    id: EntryId,
    name: &str,
    at: Timestamp,
) -> Result<(), AccessFieldError> {
    let entry = access_entry(vault, id, at)?;
    access_value(&entry, name).map(|_| ())
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
pub(crate) fn access_field_len(
    vault: &Vault,
    id: EntryId,
    name: &str,
    at: Timestamp,
) -> Result<usize, AccessFieldError> {
    let entry = access_entry(vault, id, at)?;
    Ok(access_value(&entry, name)?.get().len())
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
pub(crate) fn read_access_field(
    vault: &Vault,
    id: EntryId,
    name: &str,
    at: Timestamp,
) -> Result<AccessFieldValue, AccessFieldError> {
    let entry = access_entry(vault, id, at)?;
    let value = access_value(&entry, name)?;
    Ok(AccessFieldValue(Zeroizing::new(value.get().clone())))
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
pub(crate) fn access_candidates(vault: &Vault, at: Timestamp) -> Vec<AccessCandidate> {
    search::active_ids(vault)
        .into_iter()
        .filter_map(|id| access_entry(vault, id, at).ok())
        .map(|entry| AccessCandidate {
            id: entry.id(),
            title: entry.get_title().unwrap_or_default().to_owned(),
            url: Zeroizing::new(entry.get_url().unwrap_or_default().to_owned()),
        })
        .collect()
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
pub(crate) fn detail(vault: &Vault, id: EntryId) -> Option<EntryDetail> {
    let entry = vault.db.entry(id)?;
    let mut custom_fields: Vec<CustomField> = entry
        .fields
        .iter()
        .filter(|(k, _)| !STANDARD_FIELDS.contains(&k.as_str()))
        .map(|(k, v)| CustomField {
            name: k.clone(),
            value: Zeroizing::new(v.get().clone()),
            protected: v.is_protected(),
        })
        .collect();
    custom_fields.sort_by(|a, b| a.name.cmp(&b.name));
    let mut attachments: Vec<AttachmentInfo> = entry
        .attachments_named()
        .map(|(name, a)| AttachmentInfo {
            name: name.to_string(),
            size: a.data.get().len(),
        })
        .collect();
    attachments.sort_by(|a, b| a.name.cmp(&b.name));
    Some(EntryDetail {
        summary: summary(&entry),
        password: Zeroizing::new(entry.get_password().unwrap_or_default().to_string()),
        notes: entry.get(fields::NOTES).unwrap_or_default().to_string(),
        expires: expiry(&entry),
        exclude_from_health: !entry.quality_check,
        history_len: entry.history.as_ref().map_or(0, |h| h.get_entries().len()),
        has_totp: OTP_FIELDS.iter().any(|f| entry.fields.contains_key(*f)),
        totp: totp::info(vault, id),
        has_passkey: has_passkey(&entry),
        modified: entry.times.last_modification.map(to_timestamp),
        custom_fields,
        attachments,
    })
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
fn validate(edit: &EntryEdit) -> Result<(), VaultError> {
    let mut seen = std::collections::HashSet::new();
    for field in &edit.custom_fields {
        let name = field.name.as_str();
        if name.trim().is_empty() {
            return Err(VaultError::InvalidOperation("A custom field needs a name.".into()));
        }
        if STANDARD_FIELDS.contains(&name) || !seen.insert(name) {
            return Err(VaultError::InvalidOperation(format!(
                "There is already a field named \"{name}\"."
            )));
        }
    }
    Ok(())
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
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
        && before.expires == edit.expires
        && before.exclude_from_health == edit.exclude_from_health;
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
            let protect =
                name == fields::PASSWORD || entry.fields.get(name).is_some_and(keepass::db::Value::is_protected);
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
            let value = if protect {
                Value::protected(value)
            } else {
                Value::unprotected(value)
            };
            e.set(name, value);
        }
        let mut e = e.as_mut();
        for name in &removed {
            e.fields.remove(name);
        }
        if before.tags != edit.tags {
            e.tags = edit.tags.clone();
        }
        if before.exclude_from_health != edit.exclude_from_health {
            e.quality_check = !edit.exclude_from_health;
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
    vault.finish_tracked_edit(id);
    Ok(true)
}

/// Move without `EntryMut::track_changes`: that would file a history version, which KeePassXC
/// does not do for a move. Sets `LocationChanged` as KeePassXC does; the crate sets the
/// previous-parent group.
fn relocate(vault: &mut Vault, id: EntryId, to: GroupId) -> Result<(), VaultError> {
    let mut entry = vault.db.entry_mut(id).ok_or(VaultError::EntryNotFound)?;
    entry.move_to(to).map_err(|_| VaultError::GroupNotFound)?;
    entry.times.location_changed = Some(Times::now());
    let has_history = entry.history.as_ref().is_some_and(|h| !h.get_entries().is_empty());
    if has_history {
        // The crate leaves history versions pointing at the old group; see `Vault::reparse`.
        vault.reparse()?;
    }
    Ok(())
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
/// Permanently remove an entry and record a deleted object, as KeePassXC does.
pub(crate) fn remove_permanently(vault: &mut Vault, id: EntryId) -> Result<(), VaultError> {
    let entry = vault.db.entry_mut(id).ok_or(VaultError::EntryNotFound)?;
    entry.remove();
    vault.db.deleted_objects.insert(id.uuid(), Some(Times::now()));
    Ok(())
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
/// Add a new entry to `group` with a fresh id and creation/modification times, as KeePassXC
/// does. All five standard fields are written; only the password is protected.
///
pub(crate) fn create(vault: &mut Vault, group: GroupId, edit: &EntryEdit) -> Result<EntryId, VaultError> {
    validate(edit)?;
    let expiry = edit.expires.and_then(from_timestamp);
    let mut group = vault.db.group_mut(group).ok_or(VaultError::GroupNotFound)?;
    let mut entry = group.add_entry();
    let id = entry.id();
    let standard: [(&str, &str); 5] = [
        (fields::TITLE, &edit.title),
        (fields::USERNAME, &edit.username),
        (fields::PASSWORD, edit.password.as_str()),
        (fields::URL, &edit.url),
        (fields::NOTES, &edit.notes),
    ];
    for (name, value) in standard {
        let value = if name == fields::PASSWORD {
            Value::protected(value)
        } else {
            Value::unprotected(value)
        };
        entry.set(name, value);
    }
    for field in &edit.custom_fields {
        let value = field.value.as_str();
        let value = if field.protected {
            Value::protected(value)
        } else {
            Value::unprotected(value)
        };
        entry.set(field.name.clone(), value);
    }
    entry.tags = edit.tags.clone();
    entry.quality_check = !edit.exclude_from_health;
    if let Some(when) = expiry {
        entry.times.expires = Some(true);
        entry.times.expiry = when;
    }
    vault.dirty = true;
    Ok(id)
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
/// Add a new entry with its TOTP and attachments as one change. Everything is checked before
/// the first write, so an invalid TOTP secret or attachment creates nothing.
///
pub(crate) fn create_full(
    vault: &mut Vault,
    group: GroupId,
    edit: &EntryEdit,
    totp: Option<&str>,
    attachments: &[(String, Vec<u8>)],
) -> Result<EntryId, VaultError> {
    validate(edit)?;
    let otp = totp
        .map(|t| totp::otp_value(t, &edit.title, &edit.username))
        .transpose()?;
    let mut names = std::collections::HashSet::new();
    for (name, data) in attachments {
        if name.trim().is_empty() {
            return Err(VaultError::InvalidOperation("An attachment needs a name.".into()));
        }
        if !names.insert(name.as_str()) {
            return Err(VaultError::InvalidOperation(format!(
                "There is already an attachment named \"{name}\"."
            )));
        }
        if data.len() > MAX_ATTACHMENT_BYTES {
            return Err(VaultError::InvalidOperation(format!(
                "The attachment \"{name}\" is too large."
            )));
        }
    }
    let id = create(vault, group, edit)?;
    let mut entry = vault.db.entry_mut(id).ok_or(VaultError::EntryNotFound)?;
    if let Some(otp) = otp {
        entry.set("otp", Value::protected(otp));
    }
    for (name, data) in attachments {
        entry.add_attachment(name.clone(), Value::unprotected(data.clone()));
    }
    Ok(id)
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
/// Clone an entry into the same group the way KeePassXC's Clone dialog does by default: new id,
/// times reset (creation, modification, access, location), title suffixed " - Clone", every
/// other piece of data copied. Not copied: history (the `keepass` crate cannot re-id history
/// items), previous-parent.
///
pub(crate) fn duplicate(vault: &mut Vault, id: EntryId) -> Result<EntryId, VaultError> {
    let src = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?;
    let parent = src.parent().id();
    let mut copied: Vec<(String, String, bool)> = src
        .fields
        .iter()
        .map(|(k, v)| (k.clone(), v.get().clone(), v.is_protected()))
        .collect();
    copied.sort();
    let attachments: Vec<(String, Vec<u8>, bool)> = src
        .attachments_named()
        .map(|(name, a)| (name.to_string(), a.data.get().clone(), a.data.is_protected()))
        .collect();
    let autotype = src.autotype.clone();
    let tags = src.tags.clone();
    let custom_data = src.custom_data.clone();
    let (foreground, background) = (src.foreground_color.clone(), src.background_color.clone());
    let override_url = src.override_url.clone();
    let quality_check = src.quality_check;
    let icon = src.icon().cloned();
    let (expires, expiry, usage) = (src.times.expires, src.times.expiry, src.times.usage_count);

    let mut group = vault.db.group_mut(parent).ok_or(VaultError::GroupNotFound)?;
    let mut entry = group.add_entry();
    let new_id = entry.id();
    for (name, value, protect) in copied {
        let value = if name == fields::TITLE {
            format!("{value} - Clone")
        } else {
            value
        };
        entry.set(
            name,
            if protect {
                Value::protected(value)
            } else {
                Value::unprotected(value)
            },
        );
    }
    if entry.get(fields::TITLE).is_none() {
        entry.set(fields::TITLE, Value::unprotected(" - Clone"));
    }
    for (name, data, protect) in attachments {
        entry.add_attachment(
            name,
            if protect {
                Value::protected(data)
            } else {
                Value::unprotected(data)
            },
        );
    }
    entry.autotype = autotype;
    entry.tags = tags;
    entry.custom_data = custom_data;
    entry.foreground_color = foreground;
    entry.background_color = background;
    entry.override_url = override_url;
    entry.quality_check = quality_check;
    entry.times.expires = expires;
    entry.times.expiry = expiry;
    entry.times.usage_count = usage;
    match icon {
        Some(Icon::BuiltIn(n)) => entry.set_icon_builtin(n),
        // The custom icon is known to exist: the source entry refers to it.
        Some(Icon::Custom(c)) => {
            let _ = entry.set_icon_custom(c);
        }
        None => {}
    }
    vault.dirty = true;
    Ok(new_id)
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
/// Move an entry to another group. Updates `LocationChanged` and the previous-parent group.
/// Returns `false` if it is already there.
///
pub(crate) fn move_to(vault: &mut Vault, id: EntryId, to: GroupId) -> Result<bool, VaultError> {
    let current = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?.parent().id();
    if vault.db.group(to).is_none() {
        return Err(VaultError::GroupNotFound);
    }
    if current == to {
        return Ok(false);
    }
    relocate(vault, id, to)?;
    vault.dirty = true;
    Ok(true)
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
/// Recycle the entry, or delete it permanently (recording a deleted object) if it is already in
/// the recycle bin or the bin is disabled, as KeePassXC does.
///
pub(crate) fn delete(vault: &mut Vault, id: EntryId) -> Result<bool, VaultError> {
    let parent = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?.parent().id();
    if groups::bin_enabled(vault) && !groups::in_recycle_bin(vault, parent) {
        let bin = groups::ensure_recycle_bin(vault);
        relocate(vault, id, bin)?;
    } else {
        remove_permanently(vault, id)?;
    }
    vault.dirty = true;
    Ok(true)
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
/// Move an entry out of the recycle bin to its previous group if that still exists and is not
/// in the bin, else to the root. Returns `false` if the entry is not in the bin.
///
pub(crate) fn restore(vault: &mut Vault, id: EntryId) -> Result<bool, VaultError> {
    let entry = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?;
    if !groups::in_recycle_bin(vault, entry.parent().id()) {
        return Ok(false);
    }
    let target = entry
        .previous_parent()
        .map(|g| g.id())
        .filter(|g| !groups::in_recycle_bin(vault, *g))
        .unwrap_or_else(|| vault.db.root().id());
    relocate(vault, id, target)?;
    vault.dirty = true;
    Ok(true)
}
