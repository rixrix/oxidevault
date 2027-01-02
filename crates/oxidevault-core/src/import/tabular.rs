//! CSV imports: LastPass (`url,username,password,totp,extra,name,grouping,fav`), KeePassXC
//! (`Group,Title,Username,Password,URL,Notes,TOTP,Icon,Last Modified,Created`) and any other
//! CSV through a column mapping. Columns are found by header name for the first two.
//!
//! Group columns are split into nested groups: on `\` for LastPass, on `/` for KeePassXC and
//! generic files. KeePassXC writes the root group's name first, which is dropped.
//!
//! KeePassXC icon and timestamp columns are optional. Unusable values produce preview warnings.
//! LastPass `fav` is ignored, and a LastPass secure note (URL `http://sn`) imports with an empty URL.
//!
//! The `csv` reader keeps each record in its own buffers, which are not wiped when dropped.
//! @see docs/specs/140-import-export/spec.md [FR-1]
//! @see docs/specs/140-import-export/design.md [DES-OVR]

use std::path::Path;

use chrono::{DateTime, Datelike, NaiveDateTime, Timelike};
use csv::{ErrorKind, ReaderBuilder, StringRecord};
use zeroize::Zeroizing;

use super::common::{Fields, MAX_ITEMS, Warnings, clean_group_path, take_totp};
use super::{CsvMapping, CsvMetadata, ImportEntry, ImportError, ImportFormat, Parsed};
use crate::model::EntryEdit;

/// How far into the file `detect` looks to decide whether it is text.
const SNIFF_BYTES: usize = 8 * 1024;
const LASTPASS_SECURE_NOTE_URL: &str = "http://sn";

fn csv_error(e: &csv::Error) -> ImportError {
    if matches!(e.kind(), ErrorKind::Utf8 { .. }) {
        return ImportError::Malformed("the file isn't valid UTF-8 text".into());
    }
    let line = e.position().map_or(0, csv::Position::line);
    ImportError::Malformed(format!("invalid CSV, line {line}"))
}

fn records(text: &[u8]) -> csv::Reader<&[u8]> {
    ReaderBuilder::new().has_headers(false).flexible(true).from_reader(text)
}

pub(super) fn headers(text: &[u8]) -> Result<Vec<String>, ImportError> {
    let mut record = StringRecord::new();
    let found = records(text).read_record(&mut record).map_err(|e| csv_error(&e))?;
    if !found {
        return Err(ImportError::Malformed("the file is empty".into()));
    }
    Ok(record.iter().map(|h| h.trim().to_string()).collect())
}

fn lowered(headers: &[String]) -> Vec<String> {
    headers.iter().map(|h| h.to_lowercase()).collect()
}

fn position(lower: &[String], name: &str) -> Option<usize> {
    lower.iter().position(|h| h == name)
}

fn has_all(lower: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| position(lower, n).is_some())
}

const LASTPASS_REQUIRED: &[&str] = &["url", "username", "password", "name", "grouping"];
const KEEPASSXC_REQUIRED: &[&str] = &["group", "title", "username", "password", "url", "notes"];

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
/// Recognise a CSV by its header row; the extension only decides for an unknown header.
pub(super) fn detect(text: &[u8], path: &Path) -> Option<ImportFormat> {
    let head = &text[..text.len().min(SNIFF_BYTES)];
    let texty = !head.contains(&0) && std::str::from_utf8(head).map_or_else(|e| e.error_len().is_none(), |_| true);
    if !texty {
        return None;
    }
    let headers = headers(text).ok()?;
    let lower = lowered(&headers);
    if has_all(&lower, KEEPASSXC_REQUIRED) {
        Some(ImportFormat::KeePassXcCsv)
    } else if has_all(&lower, LASTPASS_REQUIRED) {
        Some(ImportFormat::LastPassCsv)
    } else if headers.len() >= 2 || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
        Some(ImportFormat::GenericCsv)
    } else {
        None
    }
}

struct Layout {
    mapping: CsvMapping,
    separator: char,
    drop_root: bool,
}

fn layout(format: ImportFormat, header: &[String], mapping: Option<&CsvMapping>) -> Result<Layout, ImportError> {
    let lower = lowered(header);
    let by_name = |names: [&str; 7]| CsvMapping {
        title: position(&lower, names[0]),
        username: position(&lower, names[1]),
        password: position(&lower, names[2]),
        url: position(&lower, names[3]),
        notes: position(&lower, names[4]),
        group: position(&lower, names[5]),
        totp: position(&lower, names[6]),
    };
    match format {
        ImportFormat::LastPassCsv => {
            if !has_all(&lower, LASTPASS_REQUIRED) {
                return Err(ImportError::Malformed(
                    "the columns of a LastPass export are missing".into(),
                ));
            }
            Ok(Layout {
                mapping: by_name(["name", "username", "password", "url", "extra", "grouping", "totp"]),
                separator: '\\',
                drop_root: false,
            })
        }
        ImportFormat::KeePassXcCsv => {
            if !has_all(&lower, KEEPASSXC_REQUIRED) {
                return Err(ImportError::Malformed(
                    "the columns of a KeePassXC export are missing".into(),
                ));
            }
            Ok(Layout {
                mapping: by_name(["title", "username", "password", "url", "notes", "group", "totp"]),
                separator: '/',
                drop_root: true,
            })
        }
        _ => {
            let mapping = mapping
                .ok_or_else(|| ImportError::Malformed("choose which column holds each field".into()))?
                .clone();
            let columns = [
                mapping.title,
                mapping.username,
                mapping.password,
                mapping.url,
                mapping.notes,
                mapping.group,
                mapping.totp,
            ];
            if columns.into_iter().flatten().any(|i| i >= header.len()) {
                return Err(ImportError::Malformed("a chosen column doesn't exist".into()));
            }
            Ok(Layout {
                mapping,
                separator: '/',
                drop_root: false,
            })
        }
    }
}

/// The host part of a URL, as a stand-in title.
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or("")
}

fn metadata_value<T>(
    value: &str,
    parse: impl FnOnce(&str) -> Option<T>,
    field: &str,
    row: u64,
    warnings: &mut Warnings,
) -> Option<T> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let parsed = parse(value);
    if parsed.is_none() {
        warnings.push(format!("CSV line {row}: {field} could not be imported."));
    }
    parsed
}

fn timestamp(value: &str) -> Option<NaiveDateTime> {
    let time = DateTime::parse_from_rfc3339(value).ok()?.naive_utc();
    // KDBX stores whole seconds, starting at year 1.
    ((1..=9999).contains(&time.year()) && time.nanosecond() == 0).then_some(time)
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
pub(super) fn read(format: ImportFormat, text: &[u8], mapping: Option<&CsvMapping>) -> Result<Parsed, ImportError> {
    let mut reader = records(text);
    let mut record = StringRecord::new();
    if !reader.read_record(&mut record).map_err(|e| csv_error(&e))? {
        return Err(ImportError::Malformed("the file is empty".into()));
    }
    let header: Vec<String> = record.iter().map(|h| h.trim().to_string()).collect();
    let layout = layout(format, &header, mapping)?;
    let map = &layout.mapping;
    let lower = lowered(&header);
    let metadata_column = |name| {
        (format == ImportFormat::KeePassXcCsv)
            .then(|| position(&lower, name))
            .flatten()
    };
    let icon = metadata_column("icon");
    let modified = metadata_column("last modified");
    let created = metadata_column("created");

    let mut entries = Vec::new();
    let mut warnings = Warnings::default();
    while reader.read_record(&mut record).map_err(|e| csv_error(&e))? {
        let cell = |column: Option<usize>| column.and_then(|i| record.get(i)).unwrap_or("");
        if [map.title, map.username, map.password, map.url, map.notes, map.totp]
            .into_iter()
            .all(|c| cell(c).trim().is_empty())
        {
            continue;
        }
        if entries.len() >= MAX_ITEMS {
            return Err(ImportError::TooLarge("more than 100,000 items".into()));
        }
        let mut url = cell(map.url).trim();
        if format == ImportFormat::LastPassCsv && url == LASTPASS_SECURE_NOTE_URL {
            url = "";
        }
        let title = match cell(map.title).trim() {
            "" => match host(url) {
                "" => "Untitled",
                h => h,
            },
            t => t,
        };
        let mut group_path = clean_group_path(cell(map.group).split(layout.separator));
        if layout.drop_root && !group_path.is_empty() {
            group_path.remove(0);
        }
        let mut fields = Fields::default();
        let totp = take_totp(
            Some(Zeroizing::new(cell(map.totp).to_string())),
            &mut fields,
            title,
            &mut warnings,
        );
        let row = record.position().map_or(0, csv::Position::line);
        let csv_metadata = CsvMetadata {
            icon: metadata_value(
                cell(icon),
                |v| v.parse::<u32>().ok().map(|n| n as usize),
                "icon",
                row,
                &mut warnings,
            ),
            modified: metadata_value(cell(modified), timestamp, "last modified", row, &mut warnings),
            created: metadata_value(cell(created), timestamp, "creation time", row, &mut warnings),
        };
        entries.push(ImportEntry {
            item_type: "Entry",
            group_path,
            edit: EntryEdit {
                title: title.to_string(),
                username: cell(map.username).to_string(),
                password: Zeroizing::new(cell(map.password).to_string()),
                url: url.to_string(),
                notes: cell(map.notes).to_string(),
                custom_fields: fields.into_vec(),
                ..EntryEdit::default()
            },
            totp,
            attachments: Vec::new(),
            csv_metadata,
        });
    }
    Ok(Parsed {
        groups: Vec::new(),
        entries,
        warnings: warnings.finish(),
    })
}
