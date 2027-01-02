//! 1Password `.1pux` export, written from 1Password's published 1PUX description: a zip with
//! `export.data` (JSON) and `files/<documentId>__<name>` for attachments.
//!
//! Accounts and vaults become groups (account, then vault). Items become entries: login fields,
//! the URL list, tags, notes, section fields as custom fields (named `Section: Field`), the
//! first one-time password as the entry's TOTP and files as attachments.
//!
//! The archive is never extracted: `export.data` and each attachment are read by name from the
//! zip index into memory, with the declared size checked before and the actual size while
//! reading, so a bomb or a lying header is refused. File names inside the zip are only lookup
//! keys; an attachment's name is reduced to a plain file name.
//!
//! Skipped or reduced, each with a warning: trashed items, unknown item types (imported as
//! plain entries), attachments missing from the archive or over 16 MiB, password history and
//! fields of a kind this importer doesn't know.
//! @see docs/specs/140-import-export/spec.md [FR-1]
//! @see docs/specs/140-import-export/design.md [DES-OVR]

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use serde::Deserialize;
use serde::de::IgnoredAny;
use zip::ZipArchive;

use super::common::{
    Fields, MAX_ATTACHMENT_BYTES, MAX_FILE_BYTES, MAX_TOTAL_ATTACHMENT_BYTES, Warnings, attachment_name,
    check_item_count, clean_group_path, label, list, loose, loose_int, loose_secret, open_regular, parse_json,
    read_up_to, take_totp, title_or_untitled, unique_name,
};
use super::{ImportEntry, ImportError, Parsed};
use crate::SecretString;
use crate::model::EntryEdit;

/// Most entries an archive may hold; a real export has one per attachment plus two.
const MAX_ZIP_ENTRIES: usize = 200_000;

#[derive(Deserialize)]
struct Data {
    #[serde(default)]
    accounts: Option<Vec<Account>>,
}

#[derive(Deserialize)]
struct Account {
    #[serde(default)]
    attrs: Option<AccountAttrs>,
    #[serde(default, deserialize_with = "list")]
    vaults: Vec<VaultData>,
}

#[derive(Deserialize)]
struct AccountAttrs {
    #[serde(default, deserialize_with = "loose")]
    name: Option<String>,
    #[serde(default, rename = "accountName", deserialize_with = "loose")]
    account_name: Option<String>,
}

#[derive(Deserialize)]
struct VaultData {
    #[serde(default)]
    attrs: Option<VaultAttrs>,
    #[serde(default, deserialize_with = "list")]
    items: Vec<ItemData>,
}

#[derive(Deserialize)]
struct VaultAttrs {
    #[serde(default, deserialize_with = "loose")]
    name: Option<String>,
}

#[derive(Deserialize)]
struct ItemData {
    #[serde(default, rename = "categoryUuid", deserialize_with = "loose")]
    category: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    state: Option<String>,
    #[serde(default)]
    details: Option<Details>,
    #[serde(default)]
    overview: Option<Overview>,
}

#[derive(Deserialize)]
struct Details {
    #[serde(default, rename = "loginFields", deserialize_with = "list")]
    login_fields: Vec<LoginField>,
    #[serde(default, rename = "notesPlain", deserialize_with = "loose")]
    notes: Option<String>,
    #[serde(default, deserialize_with = "list")]
    sections: Vec<Section>,
    #[serde(default, deserialize_with = "loose_secret")]
    password: Option<SecretString>,
    #[serde(default, rename = "documentAttributes")]
    document: Option<FileRef>,
    #[serde(default, rename = "passwordHistory", deserialize_with = "list")]
    password_history: Vec<IgnoredAny>,
}

#[derive(Deserialize)]
struct LoginField {
    #[serde(default, deserialize_with = "loose_secret")]
    value: Option<SecretString>,
    #[serde(default, deserialize_with = "loose")]
    name: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    designation: Option<String>,
    #[serde(default, rename = "fieldType", deserialize_with = "loose")]
    field_type: Option<String>,
}

#[derive(Deserialize)]
struct Section {
    #[serde(default, deserialize_with = "loose")]
    title: Option<String>,
    #[serde(default, deserialize_with = "list")]
    fields: Vec<SectionField>,
}

#[derive(Deserialize)]
struct SectionField {
    #[serde(default, deserialize_with = "loose")]
    title: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    id: Option<String>,
    #[serde(default)]
    value: Option<FieldValue>,
}

/// A section field's value: an object with one key naming its kind.
#[derive(Deserialize, Default)]
struct FieldValue {
    #[serde(default, deserialize_with = "loose")]
    string: Option<String>,
    #[serde(default, deserialize_with = "loose_secret")]
    concealed: Option<SecretString>,
    #[serde(default, deserialize_with = "loose_secret")]
    totp: Option<SecretString>,
    #[serde(default, deserialize_with = "loose")]
    url: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    phone: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    menu: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    gender: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    reference: Option<String>,
    #[serde(default, rename = "creditCardType", deserialize_with = "loose")]
    card_type: Option<String>,
    #[serde(default, rename = "creditCardNumber", deserialize_with = "loose_secret")]
    card_number: Option<SecretString>,
    #[serde(default, deserialize_with = "loose_int")]
    date: Option<i64>,
    #[serde(default, rename = "monthYear", deserialize_with = "loose_int")]
    month_year: Option<i64>,
    #[serde(default)]
    email: Option<Email>,
    #[serde(default)]
    address: Option<Address>,
    #[serde(default)]
    file: Option<FileRef>,
    #[serde(default, rename = "sshKey")]
    ssh_key: Option<SshKey>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Email {
    Plain(String),
    Detailed {
        #[serde(default)]
        email_address: Option<String>,
    },
}

#[derive(Deserialize)]
struct Address {
    #[serde(default, deserialize_with = "loose")]
    street: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    city: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    state: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    zip: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    country: Option<String>,
}

#[derive(Deserialize)]
struct SshKey {
    #[serde(default, rename = "privateKey", deserialize_with = "loose_secret")]
    private_key: Option<SecretString>,
}

/// An attached file as `export.data` describes it (`fileName` and `documentId`).
#[derive(Deserialize)]
struct FileRef {
    #[serde(default, rename = "fileName", deserialize_with = "loose")]
    file_name: Option<String>,
    #[serde(default, rename = "documentId", deserialize_with = "loose")]
    document_id: Option<String>,
}

#[derive(Deserialize)]
struct Overview {
    #[serde(default, deserialize_with = "loose")]
    title: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    url: Option<String>,
    #[serde(default, deserialize_with = "list")]
    urls: Vec<UrlItem>,
    #[serde(default, deserialize_with = "list")]
    tags: Vec<String>,
}

#[derive(Deserialize)]
struct UrlItem {
    #[serde(default, deserialize_with = "loose")]
    url: Option<String>,
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
fn open_archive(path: &Path) -> Result<ZipArchive<BufReader<File>>, ImportError> {
    let archive = ZipArchive::new(BufReader::new(open_regular(path)?))
        .map_err(|_| ImportError::Malformed("not a readable zip archive".into()))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(ImportError::TooLarge("the archive holds too many files".into()));
    }
    Ok(archive)
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
/// True if the file is a zip with an `export.data` entry.
pub(super) fn detect(path: &Path) -> bool {
    open_archive(path).is_ok_and(|a| a.index_for_name("export.data").is_some())
}

/// Read one archive entry by name. The declared size is checked first, then the read itself is
/// bounded and compared with the declaration.
fn read_entry<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    index: usize,
    limit: u64,
) -> Result<zeroize::Zeroizing<Vec<u8>>, ImportError> {
    let damaged = || ImportError::Malformed("a file in the archive is damaged".into());
    let file = archive.by_index(index).map_err(|_| damaged())?;
    if file.encrypted() || file.is_dir() {
        return Err(damaged());
    }
    let declared = file.size();
    if declared > limit {
        return Err(ImportError::TooLarge(
            "a file in the archive is over its size limit".into(),
        ));
    }
    let bytes = read_up_to(file, limit).map_err(|e| match e {
        ImportError::Io(_) => damaged(),
        other => other,
    })?;
    if bytes.len() as u64 != declared {
        return Err(damaged());
    }
    Ok(bytes)
}

/// Archive index by document id, from names like `files/<documentId>__<name>`.
fn index_files<R: Read + Seek>(archive: &ZipArchive<R>) -> HashMap<String, usize> {
    let mut files = HashMap::new();
    for index in 0..archive.len() {
        let Some(Ok(name)) = archive.name_for_index(index) else {
            continue;
        };
        let Some(rest) = name
            .strip_prefix("files/")
            .filter(|r| !r.is_empty() && !r.ends_with('/'))
        else {
            continue;
        };
        let id = rest
            .split_once("__")
            .map_or_else(|| rest.split('.').next().unwrap_or(rest), |(id, _)| id);
        files.entry(id.to_string()).or_insert(index);
    }
    files
}

struct Reader<R: Read + Seek> {
    archive: ZipArchive<R>,
    files: HashMap<String, usize>,
    attachment_bytes: u64,
    warnings: Warnings,
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
pub(super) fn read(path: &Path) -> Result<Parsed, ImportError> {
    let mut archive = open_archive(path)?;
    let index = archive
        .index_for_name("export.data")
        .ok_or_else(|| ImportError::Malformed("the archive has no export.data".into()))?;
    let json = read_entry(&mut archive, index, MAX_FILE_BYTES)?;
    let data: Data = parse_json(&json)?;
    drop(json);
    let accounts = data
        .accounts
        .ok_or_else(|| ImportError::Malformed("export.data has no accounts".into()))?;
    check_item_count(
        accounts
            .iter()
            .flat_map(|a| &a.vaults)
            .fold(0usize, |n, v| n.saturating_add(v.items.len())),
    )?;

    check_item_count(
        accounts
            .iter()
            .fold(accounts.len(), |n, account| n.saturating_add(account.vaults.len())),
    )?;
    let files = index_files(&archive);
    let mut reader = Reader {
        archive,
        files,
        attachment_bytes: 0,
        warnings: Warnings::default(),
    };
    let mut entries = Vec::new();
    let mut groups = Vec::new();
    for account in accounts {
        let account_name = account
            .attrs
            .and_then(|a| a.name.filter(|n| !n.trim().is_empty()).or(a.account_name))
            .unwrap_or_default();
        if account.vaults.is_empty() && account_name.trim().is_empty() {
            reader
                .warnings
                .push("An empty account without a name was skipped.".into());
            continue;
        }
        let account_name = if account_name.trim().is_empty() {
            "1Password".into()
        } else {
            account_name
        };
        groups.push(clean_group_path([account_name.as_str()]));
        for vault in account.vaults {
            let vault_name = vault.attrs.and_then(|a| a.name).unwrap_or_default();
            if vault.items.is_empty() && vault_name.trim().is_empty() {
                reader
                    .warnings
                    .push("An empty vault without a name was skipped.".into());
                continue;
            }
            let vault_name = if vault_name.trim().is_empty() {
                "Vault".into()
            } else {
                vault_name
            };
            let group_path = clean_group_path([account_name.as_str(), vault_name.as_str()]);
            groups.push(group_path.clone());
            for item in vault.items {
                if let Some(entry) = reader.convert(item, &group_path)? {
                    entries.push(entry);
                }
            }
        }
    }
    Ok(Parsed {
        groups,
        entries,
        warnings: reader.warnings.finish(),
    })
}

fn category_label(code: &str) -> Option<&'static str> {
    Some(match code {
        "001" => "Login",
        "002" => "Credit card",
        "003" => "Secure note",
        "004" => "Identity",
        "005" => "Password",
        "006" => "Document",
        "100" => "Software license",
        "101" => "Bank account",
        "102" => "Database",
        "103" => "Driver license",
        "104" => "Outdoor license",
        "105" => "Membership",
        "106" => "Passport",
        "107" => "Reward program",
        "108" => "Social security number",
        "109" => "Wireless router",
        "110" => "Server",
        "111" => "Email account",
        "112" => "API credential",
        "113" => "Medical record",
        "114" => "SSH key",
        _ => return None,
    })
}

impl<R: Read + Seek> Reader<R> {
    fn convert(&mut self, item: ItemData, group_path: &[String]) -> Result<Option<ImportEntry>, ImportError> {
        let overview = item.overview;
        let title = title_or_untitled(overview.as_ref().and_then(|o| o.title.clone()));
        let shown = label(&title);
        if item.state.as_deref() == Some("trashed") {
            self.warnings.push(format!("{shown}: it was in the trash, skipped."));
            return Ok(None);
        }
        let item_type = item.category.as_deref().and_then(category_label).unwrap_or_else(|| {
            self.warnings
                .push(format!("{shown}: unknown item type, imported as a plain entry."));
            "Entry"
        });
        let Some(details) = item.details else {
            self.warnings.push(format!("{shown}: it has no details, skipped."));
            return Ok(None);
        };

        let mut edit = EntryEdit {
            title,
            notes: details.notes.clone().unwrap_or_default(),
            ..EntryEdit::default()
        };
        let mut fields = Fields::default();
        let mut attachments: Vec<(String, Vec<u8>)> = Vec::new();
        let mut names = HashSet::new();
        let mut totp: Option<SecretString> = None;

        if let Some(overview) = overview {
            let mut urls = overview
                .url
                .into_iter()
                .chain(overview.urls.into_iter().filter_map(|u| u.url));
            let mut seen = HashSet::new();
            for url in urls.by_ref().filter(|u| !u.trim().is_empty()) {
                if !seen.insert(url.clone()) {
                    continue;
                }
                if edit.url.is_empty() {
                    edit.url = url;
                } else {
                    fields.additional_url(seen.len() - 1, url);
                }
            }
            edit.tags = overview
                .tags
                .into_iter()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
        }

        if item.state.as_deref() == Some("archived") && !edit.tags.iter().any(|tag| tag == "Archived") {
            edit.tags.push("Archived".into());
        }

        for field in details.login_fields {
            let value = field.value.unwrap_or_default();
            match field.designation.as_deref() {
                Some("username") if edit.username.is_empty() => edit.username = value.to_string(),
                Some("password") if edit.password.is_empty() => edit.password = value,
                _ => {
                    let protected = field.field_type.as_deref() == Some("P");
                    fields.secret(field.name.as_deref().unwrap_or(""), value, protected);
                }
            }
        }
        if edit.password.is_empty() {
            edit.password = details.password.unwrap_or_default();
        }

        let mut unsupported = false;
        for section in details.sections {
            let prefix = section.title.as_deref().map(str::trim).filter(|t| !t.is_empty());
            for field in section.fields {
                let Some(value) = field.value else { continue };
                let base = field.title.or(field.id).unwrap_or_default();
                let name = match prefix {
                    Some(p) => format!("{p}: {base}"),
                    None => base,
                };
                if let Some(file) = &value.file {
                    if let Some(a) = self.attachment(file, &shown, &mut names)? {
                        attachments.push(a);
                    }
                } else if let Some(secret) = value.totp {
                    if totp.is_none() {
                        totp = take_totp(Some(secret), &mut fields, &edit.title, &mut self.warnings);
                    } else {
                        fields.secret(&name, secret, true);
                    }
                } else if !add_field(&mut fields, &name, &value) {
                    unsupported = true;
                }
            }
        }
        if unsupported {
            self.warnings
                .push(format!("{shown}: a field of an unknown kind isn't imported."));
        }
        if let Some(a) = details
            .document
            .as_ref()
            .map(|doc| self.attachment(doc, &shown, &mut names))
            .transpose()?
            .flatten()
        {
            attachments.push(a);
        }
        if !details.password_history.is_empty() {
            self.warnings.push(format!("{shown}: password history isn't imported."));
        }
        edit.custom_fields = fields.into_vec();
        Ok(Some(ImportEntry {
            item_type,
            group_path: group_path.to_vec(),
            edit,
            totp,
            attachments,
            csv_metadata: Default::default(),
        }))
    }

    /// Read an attached file from the archive. A missing or oversize file is a warning; going
    /// over the total memory budget stops the import.
    fn attachment(
        &mut self,
        file: &FileRef,
        shown: &str,
        names: &mut HashSet<String>,
    ) -> Result<Option<(String, Vec<u8>)>, ImportError> {
        let name = attachment_name(file.file_name.as_deref().unwrap_or(""));
        let Some(&index) = file.document_id.as_ref().and_then(|id| self.files.get(id)) else {
            self.warnings
                .push(format!("{shown}: the file {} isn't in the export.", label(&name)));
            return Ok(None);
        };
        let declared = self.archive.by_index(index).map(|f| f.size()).unwrap_or(0);
        if declared > MAX_ATTACHMENT_BYTES {
            self.warnings
                .push(format!("{shown}: the file {} is over 16 MiB, skipped.", label(&name)));
            return Ok(None);
        }
        self.attachment_bytes = self.attachment_bytes.saturating_add(declared);
        if self.attachment_bytes > MAX_TOTAL_ATTACHMENT_BYTES {
            return Err(ImportError::TooLarge(
                "the attached files add up to over 256 MiB".into(),
            ));
        }
        let bytes = read_entry(&mut self.archive, index, MAX_ATTACHMENT_BYTES)?;
        Ok(Some((unique_name(&name, names), bytes.to_vec())))
    }
}

/// Add a plain or concealed section field. Returns false if its kind isn't known.
fn add_field(fields: &mut Fields, name: &str, v: &FieldValue) -> bool {
    let plain = [
        &v.string,
        &v.url,
        &v.phone,
        &v.menu,
        &v.gender,
        &v.reference,
        &v.card_type,
    ];
    if let Some(text) = plain.into_iter().flatten().next() {
        fields.text(name, text, false);
    } else if let Some(secret) = v.concealed.as_ref().or(v.card_number.as_ref()) {
        fields.secret(name, secret.clone(), true);
    } else if let Some(secs) = v.date {
        let shown =
            chrono::DateTime::from_timestamp(secs, 0).map_or_else(|| secs.to_string(), |d| d.date_naive().to_string());
        fields.text(name, &shown, false);
    } else if let Some(ym) = v.month_year {
        fields.text(name, &format!("{}/{:02}", ym / 100, ym % 100), false);
    } else if let Some(email) = &v.email {
        let text = match email {
            Email::Plain(s) => s.as_str(),
            Email::Detailed { email_address } => email_address.as_deref().unwrap_or(""),
        };
        fields.text(name, text, false);
    } else if let Some(a) = &v.address {
        let parts: Vec<&str> = [&a.street, &a.city, &a.state, &a.zip, &a.country]
            .into_iter()
            .filter_map(|p| p.as_deref())
            .filter(|p| !p.trim().is_empty())
            .collect();
        fields.text(name, &parts.join(", "), false);
    } else if let Some(key) = v.ssh_key.as_ref().and_then(|k| k.private_key.as_ref()) {
        fields.secret(name, key.clone(), true);
    } else {
        return v.ssh_key.is_some();
    }
    true
}
