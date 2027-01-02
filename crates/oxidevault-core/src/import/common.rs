//! Limits, file reading and small helpers shared by the importers.
//! @see docs/specs/140-import-export/spec.md [FR-1]
//! @see docs/specs/140-import-export/design.md [DES-OVR]

use std::collections::HashSet;
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use zeroize::Zeroizing;

use super::ImportError;
use crate::SecretString;
use crate::entries::STANDARD_FIELDS;
use crate::model::CustomField;
use crate::totp;

/// Largest export file read, and the most any one zip entry may inflate to.
pub(super) const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Most items (entries, or CSV rows) one import may contain.
pub(crate) const MAX_ITEMS: usize = 100_000;
/// Largest single attachment an importer keeps.
pub(super) const MAX_ATTACHMENT_BYTES: u64 = crate::entries::MAX_ATTACHMENT_BYTES as u64;
/// Most attachment bytes one import may hold in memory.
pub(super) const MAX_TOTAL_ATTACHMENT_BYTES: u64 = 256 * 1024 * 1024;
/// Deepest group nesting an import creates; deeper levels are folded into the last group.
const MAX_GROUP_DEPTH: usize = 16;
const MAX_NAME_CHARS: usize = 255;
const MAX_WARNINGS: usize = 200;
const MAX_LABEL_CHARS: usize = 60;
/// Attributes the vault uses for its own purposes; an imported custom field never takes them.
const RESERVED_FIELDS: &[&str] = &["otp", "TOTP Seed", "TOTP Settings"];

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
/// Open a regular file for reading. Devices, pipes and directories are refused so that a
/// "file" can't make the read run forever.
pub(super) fn open_regular(path: &Path) -> Result<File, ImportError> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(ImportError::Malformed("not a regular file".into()));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(ImportError::TooLarge("the file is over 64 MiB".into()));
    }
    Ok(file)
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
/// Read up to `limit` bytes, failing if the stream has more. The size a file claims is never
/// trusted: the read itself is bounded.
pub(super) fn read_up_to(reader: impl Read, limit: u64) -> Result<Zeroizing<Vec<u8>>, ImportError> {
    let mut bytes = Zeroizing::new(Vec::new());
    reader.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(ImportError::TooLarge("the data is larger than its limit".into()));
    }
    Ok(bytes)
}

pub(super) fn read_file(path: &Path) -> Result<Zeroizing<Vec<u8>>, ImportError> {
    read_up_to(open_regular(path)?, MAX_FILE_BYTES)
}

pub(super) fn is_zip(path: &Path) -> Result<bool, ImportError> {
    let mut magic = [0u8; 4];
    let mut file = open_regular(path)?;
    let n = file.read(&mut magic)?;
    Ok(n == 4 && magic == *b"PK\x03\x04")
}

pub(super) fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

pub(super) fn check_item_count(count: usize) -> Result<(), ImportError> {
    if count > MAX_ITEMS {
        return Err(ImportError::TooLarge("more than 100,000 items".into()));
    }
    Ok(())
}

/// Describe a JSON error by kind and position only: serde's own text can quote the value.
pub(super) fn json_error(e: &serde_json::Error) -> ImportError {
    use serde_json::error::Category;
    let what = match e.classify() {
        Category::Io => "couldn't read the data",
        Category::Syntax => "invalid JSON",
        Category::Data => "unexpected content",
        Category::Eof => "the file ends early",
    };
    ImportError::Malformed(format!("{what}, line {}", e.line()))
}

pub(super) fn parse_json<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, ImportError> {
    serde_json::from_slice(bytes).map_err(|e| json_error(&e))
}

/// A title as shown in a warning: quoted, without control characters, and short.
pub(super) fn label(title: &str) -> String {
    let clean: String = title.chars().filter(|c| !c.is_control()).collect();
    let mut shown: String = clean.chars().take(MAX_LABEL_CHARS).collect();
    if clean.chars().count() > MAX_LABEL_CHARS {
        shown.push('…');
    }
    format!("\"{shown}\"")
}

pub(super) fn title_or_untitled(title: Option<String>) -> String {
    title
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "Untitled".into())
}

/// Warnings with an upper bound, so a hostile file can't make the list itself huge.
#[derive(Default)]
pub(super) struct Warnings {
    list: Vec<String>,
    dropped: usize,
}

impl Warnings {
    pub(super) fn push(&mut self, message: String) {
        if self.list.len() < MAX_WARNINGS {
            self.list.push(message);
        } else {
            self.dropped += 1;
        }
    }

    pub(super) fn finish(mut self) -> Vec<String> {
        if self.dropped > 0 {
            self.list.push(format!("{} more warnings not shown.", self.dropped));
        }
        self.list
    }
}

/// Group names from an export, made safe to create: trimmed, no empty levels, bounded depth
/// and length.
pub(crate) fn clean_group_path<S: AsRef<str>>(parts: impl IntoIterator<Item = S>) -> Vec<String> {
    let mut names = parts
        .into_iter()
        .map(|part| part.as_ref().trim().chars().take(MAX_NAME_CHARS).collect::<String>())
        .filter(|name| !name.is_empty());
    let mut path: Vec<_> = names.by_ref().take(MAX_GROUP_DEPTH - 1).collect();
    if let Some(mut last) = names.next() {
        // A deeply nested name may occupy the whole export. Fold only the characters we keep.
        let mut remaining = MAX_NAME_CHARS - last.chars().count();
        for name in names {
            if remaining == 0 {
                break;
            }
            last.push('/');
            remaining -= 1;
            for ch in name.chars().take(remaining) {
                last.push(ch);
                remaining -= 1;
            }
        }
        path.push(last);
    }
    path
}

/// Custom fields for one entry, with names that are always valid and unique.
#[derive(Default)]
pub(super) struct Fields {
    list: Vec<CustomField>,
    used: HashSet<String>,
}

impl Fields {
    /// KeePassXC treats every field starting with KP2A_URL as a URL. Only genuine URLs
    /// may use that prefix, even when the source contains a custom field with the same name.
    pub(super) fn additional_url(&mut self, index: usize, url: String) {
        self.list.push(CustomField {
            name: format!("KP2A_URL_{index}"),
            value: Zeroizing::new(url),
            protected: false,
        });
    }

    pub(super) fn text(&mut self, name: &str, value: &str, protected: bool) {
        self.secret(name, Zeroizing::new(value.to_string()), protected);
    }

    /// Add a field; an empty value adds nothing.
    pub(super) fn secret(&mut self, name: &str, value: SecretString, protected: bool) {
        if value.trim().is_empty() {
            return;
        }
        let base: String = name.trim().chars().take(MAX_NAME_CHARS).collect();
        let base = if base.is_empty() {
            "Field".to_string()
        } else if base.starts_with("KP2A_URL") {
            format!("Imported {base}")
        } else {
            base
        };
        let mut candidate = base.clone();
        let mut n = 1;
        while STANDARD_FIELDS.contains(&candidate.as_str())
            || RESERVED_FIELDS.contains(&candidate.as_str())
            || self.used.contains(&candidate)
        {
            n += 1;
            candidate = format!("{base} ({n})");
        }
        self.used.insert(candidate.clone());
        self.list.push(CustomField {
            name: candidate,
            value,
            protected,
        });
    }

    pub(super) fn into_vec(self) -> Vec<CustomField> {
        self.list
    }
}

/// Turn the TOTP text of an export into something the vault accepts. Steam's `steam://SECRET`
/// becomes KeePassXC's Steam form. Text the vault can't use stays as a protected custom field
/// so nothing is lost, with a warning.
pub(super) fn take_totp(
    raw: Option<SecretString>,
    fields: &mut Fields,
    title: &str,
    warnings: &mut Warnings,
) -> Option<SecretString> {
    let raw = raw?;
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    let normalised = match text.strip_prefix("steam://") {
        Some(secret) => Zeroizing::new(format!("otpauth://totp/Steam?secret={secret}&digits=5&encoder=steam")),
        None => Zeroizing::new(text.to_string()),
    };
    if totp::otp_value(&normalised, "", "").is_ok() {
        return Some(normalised);
    }
    fields.secret("One-time password", raw.clone(), true);
    warnings.push(format!(
        "{}: the one-time password isn't in a format OxideVault reads; kept as a custom field.",
        label(title)
    ));
    None
}

/// A file name from an export, reduced to a plain name: no folders, no control characters.
pub(super) fn attachment_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base.chars().filter(|c| !c.is_control()).collect();
    let clean: String = clean.trim().chars().take(MAX_NAME_CHARS).collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        "attachment".into()
    } else {
        clean
    }
}

/// Make `name` unique among `taken`, as a file manager would: `a.txt`, `a (2).txt`.
pub(super) fn unique_name(name: &str, taken: &mut HashSet<String>) -> String {
    let mut candidate = name.to_string();
    let mut n = 1;
    while !taken.insert(candidate.clone()) {
        n += 1;
        candidate = format!("{name} ({n})");
    }
    candidate
}

// ---- tolerant JSON strings ----
//
// Exports are written by other programs and sometimes put a number or a boolean where a string
// is expected. These readers accept any scalar as text and ignore anything structured, so one
// odd field never fails a whole import, and serde's error text (which can quote a value) is
// never produced for it.

struct LooseVisitor;

impl<'de> Visitor<'de> for LooseVisitor {
    type Value = Option<String>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a value")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok(Some(v.to_string()))
    }

    fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
        Ok(Some(v))
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
        Ok(Some(v.to_string()))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
        Ok(Some(v.to_string()))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
        Ok(Some(v.to_string()))
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
        Ok(Some(v.to_string()))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_any(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(None)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(None)
    }
}

/// For `#[serde(default, deserialize_with = "loose")]` on an `Option<String>`.
pub(super) fn loose<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    d.deserialize_any(LooseVisitor)
}

/// As [`loose`], for a value that is a secret and must be wiped when dropped.
pub(super) fn loose_secret<'de, D: Deserializer<'de>>(d: D) -> Result<Option<SecretString>, D::Error> {
    loose(d).map(|v| v.map(Zeroizing::new))
}

/// A whole number, or `None` for anything else, without failing the document.
pub(super) fn loose_int<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(loose(d)?.and_then(|s| s.trim().parse().ok()))
}

/// A list that may be `null` or missing.
pub(super) fn list<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    Ok(Option::<Vec<T>>::deserialize(d)?.unwrap_or_default())
}
