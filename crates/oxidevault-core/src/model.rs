//! Plain data types shared by the vault service and its clients (UI, future CLI and bridge).
//! No UI types, no closures. `Debug` output never contains secret values.
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]

use std::fmt;
use std::path::PathBuf;

pub use keepass::db::{EntryId, GroupId};

use crate::SecretString;

/// Seconds since the Unix epoch, UTC.
pub type Timestamp = i64;

/// What the user supplies to unlock a vault. At least one part is required.
#[derive(Clone, Default)]
pub struct Credentials {
    pub password: Option<SecretString>,
    pub key_file: Option<PathBuf>,
}

impl Credentials {
    pub fn password(password: SecretString) -> Self {
        Self {
            password: Some(password),
            key_file: None,
        }
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("password", &self.password.as_ref().map(|_| "[redacted]"))
            .field("key_file", &self.key_file)
            .finish()
    }
}

/// A group and its subgroups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupNode {
    pub id: GroupId,
    pub name: String,
    /// Entries directly in this group.
    pub entry_count: usize,
    pub is_recycle_bin: bool,
    pub children: Vec<GroupNode>,
}

/// The entry metadata needed to choose a binding or match a login in the desktop.
pub struct AccessCandidate {
    pub id: EntryId,
    pub title: String,
    pub url: SecretString,
}

impl fmt::Debug for AccessCandidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessCandidate")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// A single current field value, wiped on drop and redacted in diagnostics.
pub struct AccessFieldValue(pub(crate) SecretString);

impl AccessFieldValue {
    /// Borrow the field for delivery to its intended recipient.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for AccessFieldValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccessFieldValue([redacted])")
    }
}

/// Why a field or entry is unavailable in the current vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AccessFieldError {
    #[error("The entry is missing.")]
    EntryMissing,
    #[error("The entry is in the recycle bin.")]
    Recycled,
    #[error("The entry has expired.")]
    Expired,
    #[error("This field cannot be selected.")]
    IneligibleField,
    #[error("The field is missing.")]
    FieldMissing,
}

/// A salted digest of one entry's current content, for noticing any change to it.
///
/// Two revisions compare equal only if they were computed with the same salt over the same
/// entry content. Equality runs in constant time. The digest is never printed and cannot be
/// read out, so it stays in process memory.
///
/// @see docs/specs/320-approvals/spec.md [FR-3]
/// @see docs/specs/320-approvals/design.md [DES-GRANT]
#[derive(Clone, PartialEq, Eq)]
pub struct AccessRevision(pub(crate) hmac::digest::CtOutput<sha2::Sha256>);

impl AccessRevision {
    /// The shortest salt accepted, in bytes.
    pub const MIN_SALT_LEN: usize = 16;
}

impl fmt::Debug for AccessRevision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccessRevision([redacted])")
    }
}

/// Why an entry revision could not be computed. Any of these ends an approval.
///
/// @see docs/specs/320-approvals/spec.md [FR-3]
/// @see docs/specs/320-approvals/design.md [DES-GRANT]
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AccessRevisionError {
    /// The salt is shorter than [`AccessRevision::MIN_SALT_LEN`].
    #[error("The revision salt is too short.")]
    SaltTooShort,
    /// The entry is unavailable for the same reason the other access reads give.
    #[error(transparent)]
    Entry(#[from] AccessFieldError),
}

/// One row in the entry list. Contains no secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntrySummary {
    pub id: EntryId,
    pub title: String,
    pub username: String,
    pub url: String,
    /// Group names from the root's child down, e.g. `["Email"]`. Empty for root entries.
    pub group_path: Vec<String>,
    pub tags: Vec<String>,
    /// True if the entry has a TOTP attribute in any supported storage format.
    pub has_totp: bool,
    /// True if the entry stores a passkey.
    pub has_passkey: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct CustomField {
    pub name: String,
    pub value: SecretString,
    pub protected: bool,
}

impl fmt::Debug for CustomField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CustomField({:?}, protected: {})", self.name, self.protected)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentInfo {
    pub name: String,
    pub size: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TotpFormat {
    /// KeePassXC default: `otp` attribute holding an `otpauth://` URL.
    OtpUrl,
    /// `TOTP Seed` + `TOTP Settings`.
    LegacySeed,
    /// KeePass 2 `TimeOtp-*` attributes.
    KeePass2,
    Steam,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TotpInfo {
    pub digits: u8,
    pub period: u32,
    pub format: TotpFormat,
}

#[derive(Clone, PartialEq, Eq)]
pub struct TotpCode {
    pub code: String,
    pub seconds_left: u32,
}

impl fmt::Debug for TotpCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TotpCode([redacted], {}s left)", self.seconds_left)
    }
}

/// One earlier version of an entry. Index 0 is the oldest, as stored in the vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryItem {
    pub index: usize,
    pub title: String,
    pub modified: Option<Timestamp>,
}

/// Everything shown in the detail view.
#[derive(Clone)]
pub struct EntryDetail {
    pub summary: EntrySummary,
    pub password: SecretString,
    pub notes: String,
    /// Sorted by name.
    pub custom_fields: Vec<CustomField>,
    pub expires: Option<Timestamp>,
    /// KeePassXC's QualityCheck is disabled for this entry.
    pub exclude_from_health: bool,
    /// Sorted by name.
    pub attachments: Vec<AttachmentInfo>,
    pub history_len: usize,
    /// True if any known TOTP attribute is present, even before it can be parsed.
    pub has_totp: bool,
    pub totp: Option<TotpInfo>,
    pub has_passkey: bool,
    pub modified: Option<Timestamp>,
}

impl fmt::Debug for EntryDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EntryDetail")
            .field("summary", &self.summary)
            .field("password", &"[redacted]")
            .field("custom_fields", &self.custom_fields)
            .field("attachments", &self.attachments)
            .finish_non_exhaustive()
    }
}

/// The complete editable data of an entry. Applying it replaces all of these on the entry;
/// build it from the current [`EntryDetail`] and change what the user changed.
#[derive(Clone, Default)]
pub struct EntryEdit {
    pub title: String,
    pub username: String,
    pub password: SecretString,
    pub url: String,
    pub notes: String,
    pub custom_fields: Vec<CustomField>,
    pub tags: Vec<String>,
    pub expires: Option<Timestamp>,
    pub exclude_from_health: bool,
}

impl From<&EntryDetail> for EntryEdit {
    fn from(d: &EntryDetail) -> Self {
        Self {
            title: d.summary.title.clone(),
            username: d.summary.username.clone(),
            password: d.password.clone(),
            url: d.summary.url.clone(),
            notes: d.notes.clone(),
            custom_fields: d.custom_fields.clone(),
            tags: d.summary.tags.clone(),
            expires: d.expires,
            exclude_from_health: d.exclude_from_health,
        }
    }
}

impl fmt::Debug for EntryEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EntryEdit")
            .field("title", &self.title)
            .finish_non_exhaustive()
    }
}

/// Edit only the five standard fields and leave other data intact.
#[derive(Clone, Default)]
pub struct LoginEdit {
    pub title: String,
    pub username: String,
    pub password: SecretString,
    pub url: String,
    pub notes: String,
}

impl fmt::Debug for LoginEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginEdit")
            .field("title", &self.title)
            .finish_non_exhaustive()
    }
}

/// Which entries a list or search covers. Everything except `RecycleBin` excludes the bin.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SearchScope {
    #[default]
    All,
    /// This group and its subgroups.
    Group(GroupId),
    Tag(String),
    RecycleBin,
}
