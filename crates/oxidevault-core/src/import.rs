//! Importers for exports from other password managers.
//!
//! Each importer is a pure parser: it reads an export file into an [`ImportPlan`] and never
//! touches a vault. Applying a plan is `VaultService::import`. Export files are plaintext, so
//! the file is read once into zeroising memory, never copied or cached, and messages name item
//! titles only.
//!
//! Every limit is checked while reading, not after: a file over 64 MiB, a zip entry that
//! inflates past its declared size, more than 100,000 items or an attachment over 16 MiB is
//! refused or skipped, whatever the file claims about itself.
//! @see docs/specs/140-import-export/spec.md [FR-1] [NFR-1]
//! @see docs/specs/140-import-export/design.md [DES-OVR]

mod bitwarden;
mod common;
mod onepux;
mod tabular;

use std::fmt;
use std::path::Path;

use thiserror::Error;

use crate::SecretString;
use crate::model::EntryEdit;

pub(crate) use common::{MAX_ITEMS, clean_group_path};

/// A supported export format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportFormat {
    BitwardenJson,
    OnePassword1pux,
    LastPassCsv,
    KeePassXcCsv,
    GenericCsv,
}

/// Which CSV column (by index) holds which field, for [`ImportFormat::GenericCsv`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CsvMapping {
    pub title: Option<usize>,
    pub username: Option<usize>,
    pub password: Option<usize>,
    pub url: Option<usize>,
    pub notes: Option<usize>,
    pub group: Option<usize>,
    pub totp: Option<usize>,
}

/// One entry to create, with the group path it belongs under.
#[derive(Clone)]
pub struct ImportEntry {
    /// Source category for the import preview. CSV rows use "Entry".
    pub item_type: &'static str,
    pub group_path: Vec<String>,
    pub edit: EntryEdit,
    /// An `otpauth://` URL or a bare secret.
    pub totp: Option<SecretString>,
    pub attachments: Vec<(String, Vec<u8>)>,
    pub(crate) csv_metadata: CsvMetadata,
}

/// Metadata carried by the KeePassXC CSV format.
#[derive(Clone, Default)]
pub(crate) struct CsvMetadata {
    pub(crate) icon: Option<usize>,
    pub(crate) modified: Option<chrono::NaiveDateTime>,
    pub(crate) created: Option<chrono::NaiveDateTime>,
}

impl fmt::Debug for ImportEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImportEntry")
            .field("group_path", &self.group_path)
            .field("title", &self.edit.title)
            .finish_non_exhaustive()
    }
}

/// Everything an export file would add to a vault, plus what could not be read.
#[derive(Debug, Clone)]
pub struct ImportPlan {
    pub format: ImportFormat,
    /// Paths declared by the source, including groups without entries.
    pub groups: Vec<Vec<String>>,
    pub entries: Vec<ImportEntry>,
    /// Human-readable notes about skipped or partly imported items. Titles and types only.
    pub warnings: Vec<String>,
}

impl ImportPlan {
    /// Whether the export has neither groups nor entries to apply.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.groups.is_empty()
    }
}

/// Why an export could not be read. Messages never contain field values.
#[derive(Debug, Error)]
pub enum ImportError {
    #[error("Couldn't read the export file: {0}")]
    Io(#[from] std::io::Error),
    #[error("This file isn't an export OxideVault can read.")]
    UnknownFormat,
    #[error("The export file is damaged or not in the expected format ({0}).")]
    Malformed(String),
    #[error("The export is too large to import ({0}).")]
    TooLarge(String),
}

/// What an importer returns before the format is attached.
pub(crate) struct Parsed {
    pub(crate) groups: Vec<Vec<String>>,
    pub(crate) entries: Vec<ImportEntry>,
    pub(crate) warnings: Vec<String>,
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
/// Work out the format from the file's content (the file name only breaks ties for CSV).
pub fn detect_format(path: &Path) -> Result<ImportFormat, ImportError> {
    if common::is_zip(path)? {
        return if onepux::detect(path) {
            Ok(ImportFormat::OnePassword1pux)
        } else {
            Err(ImportError::UnknownFormat)
        };
    }
    let bytes = common::read_file(path)?;
    let text = common::strip_bom(&bytes);
    match text.iter().find(|b| !b.is_ascii_whitespace()) {
        Some(b'{') if bitwarden::detect(text) => Ok(ImportFormat::BitwardenJson),
        None | Some(b'{') => Err(ImportError::UnknownFormat),
        Some(_) => tabular::detect(text, path).ok_or(ImportError::UnknownFormat),
    }
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
/// The header row of a CSV export, for building a [`CsvMapping`].
pub fn csv_headers(path: &Path) -> Result<Vec<String>, ImportError> {
    let bytes = common::read_file(path)?;
    tabular::headers(common::strip_bom(&bytes))
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
/// Parse an export file. `mapping` is required for [`ImportFormat::GenericCsv`] and ignored otherwise.
pub fn read_export(path: &Path, format: ImportFormat, mapping: Option<&CsvMapping>) -> Result<ImportPlan, ImportError> {
    let parsed = match format {
        ImportFormat::OnePassword1pux => onepux::read(path)?,
        ImportFormat::BitwardenJson => bitwarden::read(common::strip_bom(&common::read_file(path)?))?,
        ImportFormat::LastPassCsv | ImportFormat::KeePassXcCsv | ImportFormat::GenericCsv => {
            tabular::read(format, common::strip_bom(&common::read_file(path)?), mapping)?
        }
    };
    Ok(ImportPlan {
        format,
        groups: parsed.groups,
        entries: parsed.entries,
        warnings: parsed.warnings,
    })
}
