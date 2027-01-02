//! Entry history: earlier versions of an entry.
//!
//! Restoring copies a version's data onto the entry and files the replaced current version
//! into history, which is what KeePassXC's "restore" does (it loads the version into the edit
//! form, and saving the form records the old current state as a new history item).
//! @see docs/specs/120-entries/spec.md [FR-3]
//! @see docs/specs/120-entries/design.md [DES-HISTORY]

use std::collections::BTreeMap;

use keepass::db::{EntryRef, Icon, Value, fields};
use zeroize::Zeroizing;

use crate::entries::{self, STANDARD_FIELDS};
use crate::error::VaultError;
use crate::model::{AttachmentInfo, CustomField, EntryDetail, EntryId, HistoryItem};
use crate::vault::Vault;

/// Attribute names that mark a TOTP secret (same set as `entries.rs`).
const OTP_FIELDS: &[&str] = &[
    "otp",
    "TOTP Seed",
    "TimeOtp-Secret",
    "TimeOtp-Secret-Base32",
    "TimeOtp-Secret-Hex",
    "TimeOtp-Secret-Base64",
];
const PASSKEY_FIELD: &str = "KPEX_PASSKEY_PRIVATE_KEY_PEM";

fn not_found() -> VaultError {
    VaultError::InvalidOperation("That history version doesn't exist.".into())
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
pub(crate) fn list(vault: &Vault, id: EntryId) -> Result<Vec<HistoryItem>, VaultError> {
    let entry = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?;
    let count = entry.history.as_ref().map_or(0, |h| h.get_entries().len());
    Ok((0..count)
        .filter_map(|index| {
            let version = entry.historical(index)?;
            Some(HistoryItem {
                index,
                title: version.get_title().unwrap_or_default().to_string(),
                modified: version.times.last_modification.map(entries::to_timestamp),
            })
        })
        .collect())
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
pub(crate) fn version(vault: &Vault, id: EntryId, index: usize) -> Result<EntryDetail, VaultError> {
    let entry = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?;
    let v = entry.historical(index).ok_or_else(not_found)?;
    let mut custom_fields: Vec<CustomField> = v
        .fields
        .iter()
        .filter(|(k, _)| !STANDARD_FIELDS.contains(&k.as_str()))
        .map(|(k, val)| CustomField {
            name: k.clone(),
            value: Zeroizing::new(val.get().clone()),
            protected: val.is_protected(),
        })
        .collect();
    custom_fields.sort_by(|a, b| a.name.cmp(&b.name));
    let mut attachments: Vec<AttachmentInfo> = v
        .attachments_named()
        .map(|(name, a)| AttachmentInfo {
            name: name.to_string(),
            size: a.data.get().len(),
        })
        .collect();
    attachments.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(EntryDetail {
        summary: entries::summary(&v),
        password: Zeroizing::new(v.get_password().unwrap_or_default().to_string()),
        notes: v.get(fields::NOTES).unwrap_or_default().to_string(),
        expires: (v.times.expires == Some(true)).then(|| entries::to_timestamp(v.times.expiry)),
        exclude_from_health: !v.quality_check,
        history_len: 0,
        has_totp: OTP_FIELDS.iter().any(|f| v.fields.contains_key(*f)),
        totp: None,
        has_passkey: v.fields.contains_key(PASSKEY_FIELD),
        modified: v.times.last_modification.map(entries::to_timestamp),
        custom_fields,
        attachments,
    })
}

/// The data of a version that "restore" carries over (KeePassXC copies the whole editable
/// form: fields, tags, expiry, attachments, auto-type, colours, icon, custom data).
struct Snapshot {
    fields: std::collections::HashMap<String, Value<String>>,
    tags: Vec<String>,
    expires: Option<bool>,
    expiry: chrono::NaiveDateTime,
    attachments: BTreeMap<String, Zeroizing<Vec<u8>>>,
    autotype: Option<keepass::db::AutoType>,
    custom_data: std::collections::HashMap<String, keepass::db::CustomDataItem>,
    icon: Option<Icon>,
    foreground_color: Option<keepass::db::Color>,
    background_color: Option<keepass::db::Color>,
    override_url: Option<String>,
    quality_check: bool,
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
fn snapshot(e: &EntryRef<'_>) -> Snapshot {
    Snapshot {
        fields: e.fields.clone(),
        tags: e.tags.clone(),
        expires: e.times.expires,
        expiry: e.times.expiry,
        attachments: e
            .attachments_named()
            .map(|(n, a)| (n.to_string(), Zeroizing::new(a.data.get().clone())))
            .collect(),
        autotype: e.autotype.clone(),
        custom_data: e.custom_data.clone(),
        icon: e.icon().cloned(),
        foreground_color: e.foreground_color.clone(),
        background_color: e.background_color.clone(),
        override_url: e.override_url.clone(),
        quality_check: e.quality_check,
    }
}

fn same(a: &Snapshot, b: &Snapshot) -> bool {
    let expired = |s: &Snapshot| (s.expires == Some(true)).then_some(s.expiry);
    a.fields == b.fields
        && a.tags == b.tags
        && expired(a) == expired(b)
        && a.attachments == b.attachments
        && a.autotype == b.autotype
        && a.custom_data == b.custom_data
        && a.icon == b.icon
        && a.foreground_color == b.foreground_color
        && a.background_color == b.background_color
        && a.override_url == b.override_url
        && a.quality_check == b.quality_check
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
/// Make a history version's data current. The replaced current version goes into history and
/// the modification time is set. Returns `false` if the entry already has exactly that data.
pub(crate) fn restore(vault: &mut Vault, id: EntryId, index: usize) -> Result<bool, VaultError> {
    let entry = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?;
    let target = snapshot(&entry.historical(index).ok_or_else(not_found)?);
    let current = snapshot(&entry);
    if same(&current, &target) {
        return Ok(false);
    }

    let mut entry = vault.db.entry_mut(id).ok_or(VaultError::EntryNotFound)?;
    entry.track_changes().edit(|e| {
        let mut e = e.as_mut();
        e.fields = target.fields;
        e.tags = target.tags;
        e.times.expires = target.expires;
        e.times.expiry = target.expiry;
        e.autotype = target.autotype;
        e.custom_data = target.custom_data;
        e.foreground_color = target.foreground_color;
        e.background_color = target.background_color;
        e.override_url = target.override_url;
        e.quality_check = target.quality_check;
        match target.icon {
            Some(Icon::BuiltIn(n)) => e.set_icon_builtin(n),
            Some(Icon::Custom(c)) => {
                if e.set_icon_custom(c).is_err() {
                    e.set_icon_none();
                }
            }
            None => e.set_icon_none(),
        }
        // Attachments: drop what the version doesn't have or has differently, add the rest.
        let names: Vec<String> = e.as_ref().attachments_named().map(|(n, _)| n.to_string()).collect();
        for name in names {
            if current.attachments.get(&name) != target.attachments.get(&name)
                || !target.attachments.contains_key(&name)
            {
                e.remove_attachment_by_name(&name);
            }
        }
        for (name, data) in target.attachments {
            if e.as_ref().attachment_by_name(&name).is_none() {
                e.add_attachment(name, Value::unprotected(data.to_vec()));
            }
        }
    });
    vault.finish_tracked_edit(id);
    Ok(true)
}
