//! Bitwarden "Export vault data" JSON (unencrypted), written from Bitwarden's published
//! export format.
//!
//! Folders become groups (a `/` in a folder name nests, as Bitwarden shows it). Logins, secure
//! notes, cards and identities become entries. The first URI is the entry's URL and further
//! ones become custom fields. Skipped, each with a warning: item types other than the four
//! above, linked custom fields, password history and passkeys.
//! @see docs/specs/140-import-export/spec.md [FR-1]
//! @see docs/specs/140-import-export/design.md [DES-OVR]

use std::collections::HashMap;

use serde::Deserialize;
use serde::de::IgnoredAny;

use super::common::{
    Fields, Warnings, check_item_count, clean_group_path, label, list, loose, loose_secret, parse_json, take_totp,
    title_or_untitled,
};
use super::{ImportEntry, ImportError, Parsed};
use crate::SecretString;
use crate::model::EntryEdit;

#[derive(Deserialize)]
struct Export {
    #[serde(default)]
    encrypted: bool,
    #[serde(default, deserialize_with = "list")]
    folders: Vec<Folder>,
    #[serde(default, deserialize_with = "list")]
    collections: Vec<Folder>,
    #[serde(default)]
    items: Option<Vec<Item>>,
}

#[derive(Deserialize)]
struct Folder {
    #[serde(default, deserialize_with = "loose")]
    id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    name: Option<String>,
}

/// The `type` of an item or field: a number, or something this importer doesn't know.
#[derive(Deserialize)]
#[serde(untagged)]
enum Kind {
    Number(i64),
    Other(IgnoredAny),
}

impl Kind {
    fn number(&self) -> Option<i64> {
        match self {
            Kind::Number(n) => Some(*n),
            Kind::Other(_) => None,
        }
    }
}

#[derive(Deserialize)]
struct Item {
    #[serde(default, rename = "type")]
    kind: Option<Kind>,
    #[serde(default, rename = "folderId", deserialize_with = "loose")]
    folder_id: Option<String>,
    #[serde(default, rename = "collectionIds", deserialize_with = "collection_ids")]
    collection_ids: Vec<String>,
    #[serde(default, deserialize_with = "loose")]
    name: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    notes: Option<String>,
    #[serde(default, deserialize_with = "list")]
    fields: Vec<Field>,
    #[serde(default)]
    login: Option<Login>,
    #[serde(default)]
    card: Option<Card>,
    #[serde(default)]
    identity: Option<Identity>,
    #[serde(default, rename = "passwordHistory", deserialize_with = "list")]
    password_history: Vec<IgnoredAny>,
}

#[derive(Deserialize)]
struct Field {
    #[serde(default, deserialize_with = "loose")]
    name: Option<String>,
    #[serde(default, deserialize_with = "loose_secret")]
    value: Option<SecretString>,
    #[serde(default, rename = "type")]
    kind: Option<Kind>,
}

#[derive(Deserialize)]
struct Login {
    #[serde(default, deserialize_with = "loose")]
    username: Option<String>,
    #[serde(default, deserialize_with = "loose_secret")]
    password: Option<SecretString>,
    #[serde(default, deserialize_with = "loose_secret")]
    totp: Option<SecretString>,
    #[serde(default, deserialize_with = "list")]
    uris: Vec<Uri>,
    #[serde(default, rename = "fido2Credentials", deserialize_with = "list")]
    fido2_credentials: Vec<IgnoredAny>,
}

#[derive(Deserialize)]
struct Uri {
    #[serde(default, deserialize_with = "loose")]
    uri: Option<String>,
}

#[derive(Deserialize)]
struct Card {
    #[serde(default, rename = "cardholderName", deserialize_with = "loose")]
    cardholder_name: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    brand: Option<String>,
    #[serde(default, deserialize_with = "loose_secret")]
    number: Option<SecretString>,
    #[serde(default, rename = "expMonth", deserialize_with = "loose")]
    exp_month: Option<String>,
    #[serde(default, rename = "expYear", deserialize_with = "loose")]
    exp_year: Option<String>,
    #[serde(default, deserialize_with = "loose_secret")]
    code: Option<SecretString>,
}

#[derive(Deserialize)]
struct Identity {
    #[serde(default, deserialize_with = "loose")]
    title: Option<String>,
    #[serde(default, rename = "firstName", deserialize_with = "loose")]
    first_name: Option<String>,
    #[serde(default, rename = "middleName", deserialize_with = "loose")]
    middle_name: Option<String>,
    #[serde(default, rename = "lastName", deserialize_with = "loose")]
    last_name: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    address1: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    address2: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    address3: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    city: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    state: Option<String>,
    #[serde(default, rename = "postalCode", deserialize_with = "loose")]
    postal_code: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    country: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    company: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    email: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    phone: Option<String>,
    #[serde(default, deserialize_with = "loose_secret")]
    ssn: Option<SecretString>,
    #[serde(default, deserialize_with = "loose")]
    username: Option<String>,
    #[serde(default, rename = "passportNumber", deserialize_with = "loose_secret")]
    passport_number: Option<SecretString>,
    #[serde(default, rename = "licenseNumber", deserialize_with = "loose_secret")]
    license_number: Option<SecretString>,
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
/// True if the JSON looks like a Bitwarden export: an object with `items` or `folders`.
pub(super) fn detect(bytes: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Probe {
        #[serde(default)]
        items: Option<IgnoredAny>,
        #[serde(default)]
        folders: Option<IgnoredAny>,
        #[serde(default)]
        encrypted: Option<IgnoredAny>,
    }
    serde_json::from_slice::<Probe>(bytes)
        .is_ok_and(|p| p.items.is_some() || p.folders.is_some() || p.encrypted.is_some())
}

/// Some exports put null placeholders in the collection list for unassigned items.
fn collection_ids<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(list::<_, Option<String>>(d)?.into_iter().flatten().collect())
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
pub(super) fn read(bytes: &[u8]) -> Result<Parsed, ImportError> {
    let export: Export = parse_json(bytes)?;
    if export.encrypted {
        return Err(ImportError::Malformed(
            "this is an encrypted export; export it again without a password".into(),
        ));
    }
    let items = export
        .items
        .ok_or_else(|| ImportError::Malformed("the file has no items".into()))?;
    check_item_count(items.len())?;

    check_item_count(export.folders.len().saturating_add(export.collections.len()))?;
    let mut groups = Vec::new();
    let folders = index_groups(export.folders, &mut groups);
    let collections = index_groups(export.collections, &mut groups);
    let mut warnings = Warnings::default();
    let mut entries = Vec::with_capacity(items.len());
    for item in items {
        let folder = item.folder_id.as_ref().and_then(|id| folders.get(id));
        let collection = item.collection_ids.iter().find_map(|id| collections.get(id));
        let group_path = folder
            .or(collection)
            .and_then(|i| groups.get(*i))
            .cloned()
            .unwrap_or_default();
        if item.folder_id.is_some() && folder.is_none() {
            warnings.push(format!(
                "{}: its folder isn't in the export.",
                label(item.name.as_deref().unwrap_or(""))
            ));
        }
        if !item.collection_ids.is_empty()
            && (folder.is_some() || collection.is_none() || item.collection_ids.len() > 1)
        {
            let reason = if folder.is_some() {
                "its folder was used and collection memberships were omitted"
            } else if collection.is_some() {
                "only the first available collection was used"
            } else {
                "its collections are missing or unnamed; imported without a group"
            };
            warnings.push(format!("{}: {reason}.", label(item.name.as_deref().unwrap_or(""))));
        }
        if let Some(entry) = convert(item, group_path, &mut warnings) {
            entries.push(entry);
        }
    }
    Ok(Parsed {
        groups,
        entries,
        warnings: warnings.finish(),
    })
}

/// Keep source order for group creation and use IDs only for placement.
fn index_groups(folders: Vec<Folder>, groups: &mut Vec<Vec<String>>) -> HashMap<String, usize> {
    let mut by_id = HashMap::new();
    for folder in folders {
        let path = clean_group_path(folder.name.as_deref().unwrap_or("").split('/'));
        if !path.is_empty() {
            if let Some(id) = folder.id {
                by_id.insert(id, groups.len());
            }
            groups.push(path);
        }
    }
    by_id
}

fn convert(item: Item, group_path: Vec<String>, warnings: &mut Warnings) -> Option<ImportEntry> {
    let title = title_or_untitled(item.name);
    let shown = label(&title);
    let mut fields = Fields::default();
    let mut edit = EntryEdit {
        title,
        notes: item.notes.unwrap_or_default(),
        ..EntryEdit::default()
    };
    let mut raw_totp = None;

    let item_type = match item.kind.as_ref().and_then(Kind::number) {
        Some(1) => {
            let login = item.login.unwrap_or(Login {
                username: None,
                password: None,
                totp: None,
                uris: Vec::new(),
                fido2_credentials: Vec::new(),
            });
            edit.username = login.username.unwrap_or_default();
            edit.password = login.password.unwrap_or_default();
            raw_totp = login.totp;
            let mut uris = login
                .uris
                .into_iter()
                .filter_map(|u| u.uri)
                .filter(|u| !u.trim().is_empty());
            edit.url = uris.next().unwrap_or_default();
            for (i, uri) in uris.enumerate() {
                fields.additional_url(i + 1, uri);
            }
            if !login.fido2_credentials.is_empty() {
                warnings.push(format!("{shown}: passkeys aren't imported."));
            }
            "Login"
        }
        Some(2) => "Secure note",
        Some(3) => {
            if let Some(card) = item.card {
                fields.text("Cardholder name", card.cardholder_name.as_deref().unwrap_or(""), false);
                fields.text("Brand", card.brand.as_deref().unwrap_or(""), false);
                fields.secret("Card number", card.number.unwrap_or_default(), true);
                fields.text("Expiry month", card.exp_month.as_deref().unwrap_or(""), false);
                fields.text("Expiry year", card.exp_year.as_deref().unwrap_or(""), false);
                fields.secret("Security code", card.code.unwrap_or_default(), true);
            }
            "Card"
        }
        Some(4) => {
            if let Some(id) = item.identity {
                edit.username = id.username.clone().unwrap_or_default();
                identity_fields(&mut fields, id);
            }
            "Identity"
        }
        _ => {
            warnings.push(format!("{shown}: unsupported item type, skipped."));
            return None;
        }
    };

    for field in item.fields {
        let name = field.name.unwrap_or_default();
        match field.kind.as_ref().and_then(Kind::number) {
            Some(3) => warnings.push(format!("{shown}: a linked custom field isn't imported.")),
            kind => fields.secret(&name, field.value.unwrap_or_default(), kind == Some(1)),
        }
    }
    if !item.password_history.is_empty() {
        warnings.push(format!("{shown}: password history isn't imported."));
    }

    let totp = take_totp(raw_totp, &mut fields, &edit.title, warnings);
    edit.custom_fields = fields.into_vec();
    Some(ImportEntry {
        item_type,
        group_path,
        edit,
        totp,
        attachments: Vec::new(),
        csv_metadata: Default::default(),
    })
}

fn identity_fields(fields: &mut Fields, id: Identity) {
    let plain = [
        ("Title", id.title),
        ("First name", id.first_name),
        ("Middle name", id.middle_name),
        ("Last name", id.last_name),
        ("Address 1", id.address1),
        ("Address 2", id.address2),
        ("Address 3", id.address3),
        ("City", id.city),
        ("State", id.state),
        ("Postal code", id.postal_code),
        ("Country", id.country),
        ("Company", id.company),
        ("Email", id.email),
        ("Phone", id.phone),
    ];
    for (name, value) in plain {
        fields.text(name, value.as_deref().unwrap_or(""), false);
    }
    let private = [
        ("Social security number", id.ssn),
        ("Passport number", id.passport_number),
        ("License number", id.license_number),
    ];
    for (name, value) in private {
        fields.secret(name, value.unwrap_or_default(), true);
    }
}
