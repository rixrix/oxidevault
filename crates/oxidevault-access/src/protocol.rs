//! Bounded v4 local-broker messages. OS peer checks precede this layer. Pairing,
//! connection state, replay checks and user approval belong to the desktop broker.
//!
//! Version 2 added `show_project`, its `shown` result and an optional `environment` on
//! `check_bindings`, `launch` and `show_project`. Version 3 added an optional client
//! `label` on `pair_begin`, the `list_projects` request with its bounded `projects`
//! result, and a `release` basis on every `launch` answer. Version 4 adds a build
//! identifier to `authenticate` and its answer, the `describe`, `doctor_probe`,
//! `client_overview`, `scan_exact`, `worktree_offer` and `git_credential` requests, the
//! field set a `prepare_fill` asks for, and the `declined`, `client_limited` and
//! `cooling_down` codes with the seconds to wait. Two members of version 4 came later: the
//! use of a pairing, person or agent, on `pair_begin` and on the `launch` and `doctor_probe`
//! answers, and the masking level on `launch`. A request in any other version is
//! answered with `unsupported_version` in the requester's own envelope version, and from
//! version 4 on that refusal names the answering side's version as `supported`.
//!
//! A grant exists only inside the desktop. No request creates, extends, lists, marks or
//! names one, and a `launch` answer reports a grant's end time and use number without
//! any identifier a client could present later.
//!
//! Only three answers carry a field value: `launch`, `redeem_fill` and `git_credential`.
//! Every other answer has no member that could hold one.
// @see docs/specs/300-local-access/spec.md [FR-3] [NFR-1]
// @see docs/specs/300-local-access/design.md [DES-WIRE]

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;

use serde::ser::SerializeMap as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroizing;

use crate::history::MAX_GRANT_LIFETIME;
use crate::template::{valid_client_label, valid_environment, valid_identifier};

/// Maximum encoded JSON payload, excluding its 4-byte little-endian length.
pub const MAX_FRAME: usize = 64 * 1024;
/// Version carried by every request and reply envelope.
pub const VERSION: u8 = 4;

/// Longest build identifier a client or the desktop reports, in bytes.
pub const MAX_BUILD: usize = 128;
/// Most relative paths in one `scan_exact` request, and so in its answer.
pub const MAX_SCAN_PATHS: usize = 512;
/// Maximum compact JSON size of the complete paths array, including escaping.
pub const MAX_SCAN_PATH_BYTES: usize = 32_768;

// Even if every file is unreadable, each skipped object adds at most 31 bytes
// to its quoted path. Allow 211 more for the v4 envelope, including a 128-byte
// ID, three digits for examined and the longer boolean spelling.
const _: () = assert!(MAX_SCAN_PATH_BYTES + 31 * MAX_SCAN_PATHS + 211 <= MAX_FRAME);
/// Most bytes the desktop reads for one `scan_exact` request, counted on bytes read.
/// The wire carries no content, so the desktop enforces this bound, not the decoder.
pub const MAX_SCAN_BYTES: u64 = 16 * 1024 * 1024;
/// Most project rows in a `client_overview` answer.
pub const MAX_OVERVIEW_PROJECTS: usize = 64;
/// Most timed approvals in a `client_overview` answer.
pub const MAX_OVERVIEW_APPROVALS: usize = 8;
/// Most activity rows in a `client_overview` answer.
pub const MAX_OVERVIEW_ACTIVITY: usize = 50;
/// Most encoded bytes of a `client_overview` result. The rest of [`MAX_FRAME`] holds the
/// reply envelope with the longest request ID.
pub const MAX_OVERVIEW_BYTES: usize = MAX_FRAME - 256;
/// Longest purpose a `describe` answer carries for one key, in bytes.
pub const MAX_PURPOSE: usize = 256;
/// Longest host, with its port, in a `git_credential` request, in bytes.
pub const MAX_HOST: usize = 261;
/// Longest repository path in a `git_credential` request, in bytes.
pub const MAX_GIT_PATH: usize = 4096;
/// Longest wait a `declined`, `client_limited` or `cooling_down` answer states, in seconds.
pub const MAX_RETRY_AFTER: u32 = 86_400;
/// Longest time a waiting request in a `client_overview` answer can have left, in seconds.
pub const MAX_WAITING: u32 = 3_600;

/// Most uses one grant allows: 100 for each 15 minutes of a 12-hour lifetime.
pub const MAX_GRANT_USES: u32 = 4_800;
/// Most rows, one for each project folder and environment, in a `list_projects` answer.
pub const MAX_LISTED_ENVIRONMENTS: usize = 64;
/// Most declarations in one row of a `list_projects` answer: the template's own limit.
pub const MAX_LISTED_ALIASES: usize = 128;
/// Longest alias name or key in a `list_projects` answer, in bytes.
pub const MAX_LISTED_NAME: usize = 128;
/// Most encoded bytes of rows [`ResultBody::projects`] keeps, so that the whole reply
/// stays inside [`MAX_FRAME`].
pub const MAX_LIST_BYTES: usize = 48 * 1024;

/// Pairing capability requested by a client.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Terminal,
    Browser,
}

/// Text representation of 32 random bytes, encoded as lowercase hex.
pub struct Bearer(Zeroizing<String>);

impl Bearer {
    /// Take ownership of a credential and validate its wire representation.
    ///
    /// # Errors
    /// Returns a generic error for malformed credentials.
    pub fn new(text: String) -> io::Result<Self> {
        let text = Zeroizing::new(text);
        if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err(invalid());
        }
        Ok(Self(text))
    }

    /// Borrow the paired credential at its storage or authentication boundary.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Bearer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Bearer([redacted])")
    }
}

impl Serialize for Bearer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.expose())
    }
}

impl<'de> Deserialize<'de> for Bearer {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

/// A credential field with redacted diagnostics and zeroizing owned storage.
pub struct Secret(Zeroizing<String>);

impl Secret {
    /// Take ownership of a protected field.
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    /// Borrow this value only for its intended recipient.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.expose())
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::new(String::deserialize(deserializer)?))
    }
}

/// The browser acknowledges receiving the selected fields.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Receipt {
    Received,
}

/// Browser observation after receiving the fields.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FillOutcome {
    Filled,
    #[serde(rename = "cancelled_before_write")]
    Cancelled,
    Unknown,
}

// @see docs/specs/320-approvals/spec.md [FR-6]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
/// The login fields one page step shows, and so the only fields its answer carries.
/// Required on every `prepare_fill`: an absent set is refused, never read as `both`.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FillFields {
    Both,
    Username,
    Password,
}

impl FillFields {
    /// Whether the step shows a user name field.
    #[must_use]
    pub fn username(self) -> bool {
        !matches!(self, Self::Password)
    }

    /// Whether the step shows a password field.
    #[must_use]
    pub fn password(self) -> bool {
        !matches!(self, Self::Username)
    }

    /// Whether `body` is a login answer that carries exactly the fields of this step.
    /// A reply is decoded without its request, so the requester checks this.
    #[must_use]
    pub fn admits(self, body: &ResultBody) -> bool {
        matches!(
            body,
            ResultBody::Login { username, password }
                if username.is_some() == self.username() && password.is_some() == self.password()
        )
    }
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// Who works through a pairing. The person confirms it on the desktop, and only the desktop
/// changes it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PairingUse {
    Person,
    Agent,
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// What the client says it will do with the two output streams of the command. The desktop
/// shows it and compares it with the level of a timed approval. It cannot check it.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Masking {
    /// Nothing is masked, by choice. Also what an absent member means: a client that does
    /// not know the member masks nothing.
    #[default]
    Off,
    /// Nothing is masked, and both streams go to a terminal only.
    Terminal,
    /// Only standard output is captured, and it is masked.
    Stdout,
    /// Only standard error is captured, and it is masked.
    Stderr,
    /// Both streams are captured and masked.
    Captured,
    /// Both streams are masked and the child gets no terminal.
    Full,
}

impl Masking {
    /// Every level, from no protection to the most.
    pub const ALL: [Self; 6] = [
        Self::Off,
        Self::Terminal,
        Self::Stdout,
        Self::Stderr,
        Self::Captured,
        Self::Full,
    ];

    /// Whether an approval given at this level also covers a request at `asked`, which must
    /// protect the output at least as well. Each row is written out, so a new level cannot
    /// be covered by accident.
    #[must_use]
    pub fn covers(self, asked: Self) -> bool {
        match self {
            Self::Off => true,
            Self::Terminal => asked != Self::Off,
            Self::Stdout => matches!(asked, Self::Stdout | Self::Captured | Self::Full),
            Self::Stderr => matches!(asked, Self::Stderr | Self::Captured | Self::Full),
            Self::Captured => matches!(asked, Self::Captured | Self::Full),
            Self::Full => asked == Self::Full,
        }
    }

    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes the member by reference")]
    fn is_off(&self) -> bool {
        *self == Self::Off
    }
}

/// Explicit typed client messages. Decoding alone authorizes no side effect.
#[derive(Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    PairBegin {
        role: Role,
        /// The name this client chose for itself, checked by
        /// [`valid_client_label`]. Absent when the
        /// client has none; the desktop then names the pair.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// The use the client asks for. Absent when it states none. The person decides on
        /// the pairing card.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pairing_use: Option<PairingUse>,
    },
    PairConfirm {
        code: String,
    },
    Authenticate {
        role: Role,
        bearer: Bearer,
        /// This client's build identifier, checked by [`valid_build`]. It detects a stale or
        /// shadowed helper and is not tamper protection: a replaced client can send any.
        build: String,
    },
    CheckBindings {
        project: String,
        /// Absent means the default template.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        environment: Option<String>,
    },
    /// Ask the desktop to show one project. Carries the folder and environment only,
    /// and releases nothing.
    ShowProject {
        project: String,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        environment: Option<String>,
    },
    /// List every project folder and environment bound in the open vault. Carries no
    /// field, so it cannot select another vault. Releases nothing and needs no approval.
    // Braces, because a unit variant would ignore unknown fields on read.
    ListProjects {},
    Launch {
        project: String,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        environment: Option<String>,
        executable: String,
        argv: Vec<String>,
        /// Absent reads as [`Masking::Off`].
        #[serde(default, skip_serializing_if = "Masking::is_off")]
        masking: Masking,
    },
    LaunchAck {
        request: String,
    },
    LaunchFailed {
        request: String,
    },
    WorkflowStatus {
        project: String,
        binding: String,
        #[serde(rename = "ref")]
        revision: String,
    },
    PrepareFill {
        tab_id: u32,
        document_id: String,
        origin: String,
        action: String,
        nonce: String,
        /// The fields the page step shows. The answer to the matching `redeem_fill`
        /// carries these and no other.
        fields: FillFields,
    },
    RedeemFill {
        ticket: String,
    },
    FillAck {
        ticket: String,
        receipt: Receipt,
        outcome: FillOutcome,
    },
    /// Ask for each key of one project template: its kind, alias, purpose and readiness.
    /// Releases nothing and needs no approval.
    Describe {
        project: String,
        /// Absent means the default template.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        environment: Option<String>,
    },
    /// Ask for the desktop's protocol and build, whether this connection is paired, and,
    /// for a pair, the vault state and the state of the named project. Answerable before
    /// authentication. Releases nothing and needs no approval.
    DoctorProbe {
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        project: Option<String>,
        /// Only with a project. Absent means the default template.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        environment: Option<String>,
    },
    /// Ask what this pair created or was told. Releases nothing and needs no approval.
    ClientOverview {},
    /// Ask the desktop, after an approval, to compare files in the project folder with
    /// the project's bound values. The answer never says whether anything matched.
    ScanExact {
        project: String,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        environment: Option<String>,
        /// Paths relative to the project folder, in ascending order, each once.
        paths: Vec<String>,
    },
    /// Ask whether the folder is a linked worktree of a project this vault serves, and
    /// after the person confirms, copy that project's bindings to it.
    WorktreeOffer {
        folder: String,
    },
    /// Ask, after an approval, for the credential bound to one host.
    GitCredential {
        /// Host as the requester names it, with a port when it has one.
        host: String,
        /// Repository path, sent only when the requester's configuration includes it.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
}

impl fmt::Debug for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::PairBegin { .. } => "PairBegin",
            Self::PairConfirm { .. } => "PairConfirm",
            Self::Authenticate { .. } => "Authenticate",
            Self::CheckBindings { .. } => "CheckBindings",
            Self::ShowProject { .. } => "ShowProject",
            Self::ListProjects {} => "ListProjects",
            Self::Launch { .. } => "Launch",
            Self::LaunchAck { .. } => "LaunchAck",
            Self::LaunchFailed { .. } => "LaunchFailed",
            Self::WorkflowStatus { .. } => "WorkflowStatus",
            Self::PrepareFill { .. } => "PrepareFill",
            Self::RedeemFill { .. } => "RedeemFill",
            Self::FillAck { .. } => "FillAck",
            Self::Describe { .. } => "Describe",
            Self::DoctorProbe { .. } => "DoctorProbe",
            Self::ClientOverview {} => "ClientOverview",
            Self::ScanExact { .. } => "ScanExact",
            Self::WorktreeOffer { .. } => "WorktreeOffer",
            Self::GitCredential { .. } => "GitCredential",
        })
    }
}

impl Operation {
    /// The pair role a broker must have authenticated before it serves this request.
    /// `None` for the requests that establish a pair or a session, and for
    /// `doctor_probe`, whose answer says whether this client is paired at all.
    #[must_use]
    pub fn required_role(&self) -> Option<Role> {
        match self {
            Self::PairBegin { .. }
            | Self::PairConfirm { .. }
            | Self::Authenticate { .. }
            | Self::DoctorProbe { .. } => None,
            Self::CheckBindings { .. }
            | Self::ShowProject { .. }
            | Self::ListProjects {}
            | Self::Launch { .. }
            | Self::LaunchAck { .. }
            | Self::LaunchFailed { .. }
            | Self::WorkflowStatus { .. }
            | Self::Describe { .. }
            | Self::ClientOverview {}
            | Self::ScanExact { .. }
            | Self::WorktreeOffer { .. }
            | Self::GitCredential { .. } => Some(Role::Terminal),
            Self::PrepareFill { .. } | Self::RedeemFill { .. } | Self::FillAck { .. } => Some(Role::Browser),
        }
    }

    fn valid(&self) -> bool {
        match self {
            Self::ListProjects {} | Self::ClientOverview {} => true,
            Self::DoctorProbe { project, environment } => match project {
                Some(project) => valid_path(project) && valid_scope(environment.as_deref()),
                None => environment.is_none(),
            },
            Self::Authenticate { build, .. } => valid_build(build),
            Self::PairBegin { label, .. } => label.as_deref().is_none_or(valid_client_label),
            Self::PairConfirm { code } => valid_code(code),
            Self::CheckBindings { project, environment }
            | Self::ShowProject { project, environment }
            | Self::Describe { project, environment } => valid_path(project) && valid_scope(environment.as_deref()),
            Self::ScanExact {
                project,
                environment,
                paths,
            } => valid_path(project) && valid_scope(environment.as_deref()) && valid_scan_paths(paths),
            Self::WorktreeOffer { folder } => valid_path(folder),
            // Both come from the requester and are shown on the card labelled as such.
            Self::GitCredential { host, path } => {
                valid_host(host)
                    && path
                        .as_deref()
                        .is_none_or(|path| (1..=MAX_GIT_PATH).contains(&path.len()) && displayable(path))
            }
            Self::Launch {
                project,
                environment,
                executable,
                argv,
                masking: _,
            } => {
                valid_path(project) && valid_scope(environment.as_deref()) && valid_path(executable) && valid_argv(argv)
            }
            Self::LaunchAck { request } | Self::LaunchFailed { request } => valid_id(request),
            Self::WorkflowStatus {
                project,
                binding,
                revision,
            } => {
                valid_path(project)
                    && valid_identifier(binding)
                    && revision.len() == 40
                    && revision.bytes().all(|b| b.is_ascii_hexdigit())
            }
            Self::PrepareFill {
                document_id,
                origin,
                action,
                nonce,
                ..
            } => valid_id(document_id) && valid_id(nonce) && valid_https_text(origin) && valid_https_text(action),
            Self::RedeemFill { ticket } | Self::FillAck { ticket, .. } => valid_ticket(ticket),
        }
    }
}

/// A character that changes how surrounding text is ordered or drawn without being
/// visible itself: the directional marks, embeddings, overrides and isolates, and the
/// byte order mark. Text with one can read differently from the bytes a request carries.
#[must_use]
pub fn format_mark(c: char) -> bool {
    matches!(
        c,
        '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{061c}' | '\u{feff}'
    )
}

/// Whether the text can be shown to a person as it is: no control character and no
/// [`format_mark`]. Paths a person approves on screen must pass this.
#[must_use]
pub fn displayable(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() || format_mark(c))
}

fn valid_path(text: &str) -> bool {
    Path::new(text).is_absolute() && text.len() <= 4096 && displayable(text)
}

// The name later selects a template file, so reject it before any handler sees it.
fn valid_scope(environment: Option<&str>) -> bool {
    environment.is_none_or(valid_environment)
}

fn valid_https_text(text: &str) -> bool {
    // Canonical origin, same-document and action checks belong to the operation handler.
    text.starts_with("https://") && text.len() <= 4096 && !text.chars().any(char::is_control)
}

fn valid_ticket(ticket: &str) -> bool {
    valid_id(ticket)
}

/// Whether the text is a build identifier: 1 to [`MAX_BUILD`] bytes of ASCII letters,
/// digits and `.`, `+`, `-` or `_`, so a version with build metadata or a digest fits.
#[must_use]
pub fn valid_build(text: &str) -> bool {
    (1..=MAX_BUILD).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b))
}

/// Whether the text is a path inside a folder: parts separated by `/`, none empty, `.`
/// or `..`, so it cannot start at the root, climb out or name one file two ways. The
/// desktop still opens each part without following links.
#[must_use]
pub fn valid_relative_path(text: &str) -> bool {
    (1..=4096).contains(&text.len())
        && displayable(text)
        && text
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Whether one exact scan can carry these sorted, unique project-relative paths
/// and return a receipt even when every file is skipped.
#[must_use]
pub fn valid_scan_paths(paths: &[String]) -> bool {
    (1..=MAX_SCAN_PATHS).contains(&paths.len())
        && paths.iter().all(|path| valid_relative_path(path))
        && paths.windows(2).all(|pair| pair[0] < pair[1])
        && encoded_len(&paths) <= MAX_SCAN_PATH_BYTES
}

/// Whether the receipt accounts for exactly the requested files. A standalone
/// reply cannot establish membership or the expected total.
#[must_use]
pub fn valid_scan_receipt(paths: &[String], examined: u32, skipped: &[SkippedFile]) -> bool {
    valid_scan_paths(paths)
        && usize::try_from(examined).is_ok_and(|count| paths.len().checked_sub(skipped.len()) == Some(count))
        && skipped.windows(2).all(|pair| pair[0].path < pair[1].path)
        && skipped.iter().all(|file| paths.binary_search(&file.path).is_ok())
}

/// Whether the text is a host as a credential requester names it: a DNS name or a
/// bracketed IPv6 literal, then an optional `:port`. Case is kept, because the desktop
/// compares it with the binding's host without regard to case.
fn valid_host(text: &str) -> bool {
    if !(1..=MAX_HOST).contains(&text.len()) {
        return false;
    }
    let (named, port) = if let Some(rest) = text.strip_prefix('[') {
        let Some((literal, after)) = rest.split_once(']') else {
            return false;
        };
        if literal.parse::<std::net::Ipv6Addr>().is_err() {
            return false;
        }
        if after.is_empty() {
            (true, None)
        } else {
            let Some(port) = after.strip_prefix(':') else {
                return false;
            };
            (true, Some(port))
        }
    } else {
        match text.split_once(':') {
            Some((name, port)) => (valid_dns_name(name), Some(port)),
            None => (valid_dns_name(text), None),
        }
    };
    named
        && port.is_none_or(|port| {
            (1..=5).contains(&port.len())
                && !port.starts_with('0')
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|n| n > 0)
        })
}

fn valid_dns_name(name: &str) -> bool {
    name.len() <= 253
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
}

/// Request ID and operation. The ID correlates one message on one connection.
#[derive(Debug, Deserialize, Serialize)]
pub struct Request {
    v: u8,
    id: String,
    #[serde(flatten)]
    operation: Operation,
}

impl Request {
    /// Construct a request that can be sent on the wire.
    ///
    /// # Errors
    /// Returns an error for an invalid ID or operation, including an oversized scan selection.
    pub fn new(id: &str, operation: Operation) -> io::Result<Self> {
        if !valid_id(id) || !operation.valid() {
            return Err(invalid());
        }
        Ok(Self {
            v: VERSION,
            id: id.to_owned(),
            operation,
        })
    }

    /// Connection-local request ID.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Borrow the request body.
    pub fn operation(&self) -> &Operation {
        &self.operation
    }

    /// Take the owned body for dispatch.
    pub fn into_operation(self) -> Operation {
        self.operation
    }
}

/// Readiness for one project-declared alias.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingState {
    Ready,
    Missing,
}

/// Stable, nonsecret failure categories.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    InvalidRequest,
    UnsupportedVersion,
    Unpaired,
    WrongCapability,
    Busy,
    Locked,
    Suspended,
    Disabled,
    MissingBinding,
    BindingChanged,
    PlanChanged,
    Denied,
    Cancelled,
    Expired,
    Unavailable,
    DeliveryUnknown,
    Replay,
    InvalidTemplate,
    ResultTooLarge,
    NoRun,
    NotFoundOrInaccessible,
    PermissionDenied,
    AuthenticationFailed,
    RateLimited,
    ProviderUnavailable,
    Incomplete,
    DocumentChanged,
    /// The person chose **Not now** for this folder. Carries the seconds until it may ask again.
    Declined,
    /// This client sent more requests than the desktop's limit allows. Carries the seconds
    /// to wait. The provider's own limit keeps the name `rate_limited`.
    ClientLimited,
    /// This client is paused after repeated denials. Carries the seconds to wait.
    CoolingDown,
}

impl Code {
    // @see docs/specs/320-approvals/spec.md [FR-5]
    // @see docs/specs/320-approvals/design.md [DES-LIMIT]
    // @see docs/specs/310-project-bindings/spec.md [FR-2]
    // @see docs/specs/310-project-bindings/design.md [DES-ADD]
    /// Whether a failure with this code states how long to wait, as `retry_after_s`. Only
    /// these codes carry it, and they never appear without it.
    #[must_use]
    pub fn needs_retry_after(self) -> bool {
        matches!(self, Self::Declined | Self::ClientLimited | Self::CoolingDown)
    }
}

/// State of one project folder and environment in a `list_projects` answer.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectState {
    /// Requests for it are served.
    Active,
    /// The person paused the project. Its requests are answered `suspended`.
    Paused,
    /// The desktop could not read the template, so the row lists no declaration.
    Unreadable,
}

/// One declaration of a template: the environment key, the alias it names and whether
/// that alias is bound. There is no member for a field value, an entry or a field name.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ListedAlias {
    pub name: String,
    pub key: String,
    pub state: BindingState,
}

/// One project folder and environment of the open vault.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ListedEnvironment {
    /// Canonical project folder.
    pub project: String,
    /// Absent for the default environment.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    pub state: ProjectState,
    /// In ascending key order, each key once.
    pub aliases: Vec<ListedAlias>,
}

impl ListedEnvironment {
    fn valid(&self) -> bool {
        valid_path(&self.project)
            && valid_scope(self.environment.as_deref())
            && self.aliases.len() <= MAX_LISTED_ALIASES
            && self
                .aliases
                .iter()
                .all(|alias| valid_listed_name(&alias.name) && valid_listed_name(&alias.key))
            && self.aliases.windows(2).all(|pair| pair[0].key < pair[1].key)
    }

    fn order(&self) -> (&str, Option<&str>) {
        (&self.project, self.environment.as_deref())
    }
}

/// Why a `launch` released its values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Release {
    /// The person approved this one request.
    Approved,
    /// An earlier timed approval of the same plan covered the request. These facts are
    /// for display. None of them identifies the grant, and no request accepts them back.
    Granted {
        /// When the grant ends, in seconds since the Unix epoch.
        expires_at: u64,
        /// Which use of the grant this release is, counted from 1.
        used: u32,
        /// How many uses the grant allows.
        use_limit: u32,
    },
}

impl Release {
    fn valid(self) -> bool {
        match self {
            Self::Approved => true,
            Self::Granted {
                expires_at,
                used,
                use_limit,
            } => expires_at > 0 && (1..=use_limit).contains(&used) && use_limit <= MAX_GRANT_USES,
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Basis {
    Approved,
    Granted,
}

/// Whether the desktop has a vault open, and whether it is unlocked.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VaultState {
    Unlocked,
    Locked,
    /// No vault is open.
    Closed,
}

/// Where a template key's value comes from.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyKind {
    /// The template holds the value itself.
    Literal,
    /// The template names an alias and the vault supplies the value.
    Vault,
}

// @see docs/specs/310-project-bindings/spec.md [FR-1] [NFR-1]
// @see docs/specs/310-project-bindings/design.md [DES-OVR]
/// One key of a project template in a `describe` answer. There is no member for a
/// value, an entry title or a field name: a literal's text stays in the template.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DescribedKey {
    /// The environment key.
    pub name: String,
    pub kind: KeyKind,
    /// The alias a vault key names. Absent for a literal.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// One line from a template comment, when the template gives one.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    /// Always `ready` for a literal.
    pub state: BindingState,
}

impl DescribedKey {
    fn valid(&self) -> bool {
        let shape = match self.kind {
            KeyKind::Literal => self.alias.is_none() && self.state == BindingState::Ready,
            KeyKind::Vault => self.alias.as_deref().is_some_and(valid_listed_name),
        };
        shape
            && valid_listed_name(&self.name)
            && self
                .purpose
                .as_deref()
                .is_none_or(|purpose| (1..=MAX_PURPOSE).contains(&purpose.len()) && displayable(purpose))
    }
}

/// The kind of a request this client sent, as the overview reports it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestKind {
    Launch,
    WorkflowStatus,
    ScanExact,
    WorktreeOffer,
    GitCredential,
}

impl RequestKind {
    // A Git credential request names a host, not a project folder.
    fn has_project(self) -> bool {
        self != Self::GitCredential
    }
}

/// The request of this client that waits for the person, with what it asked to run.
/// The program and arguments are the ones this client sent, and only a `launch` has them.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WaitingRequest {
    pub kind: RequestKind,
    /// Absent for a Git credential request.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub argv: Option<Vec<String>>,
    /// Seconds until the card expires, at most [`MAX_WAITING`].
    pub seconds_left: u32,
}

impl WaitingRequest {
    fn valid(&self) -> bool {
        let launch = self.kind == RequestKind::Launch;
        valid_place(self.kind, self.project.as_deref(), self.environment.as_deref())
            && self.program.is_some() == launch
            && self.argv.is_some() == launch
            && self.program.as_deref().is_none_or(valid_path)
            && self.argv.as_deref().is_none_or(valid_argv)
            && self.seconds_left <= MAX_WAITING
    }
}

// @see docs/specs/300-local-access/spec.md [FR-4] [NFR-1]
// @see docs/specs/300-local-access/design.md [DES-STATUS]
/// One timed approval this client holds. It has no member for the program, an argument
/// or an identifier, so the overview cannot list a command that needs no prompt.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalRow {
    pub project: String,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    /// Seconds until the approval ends, at most the longest grant lifetime.
    pub seconds_left: u32,
    /// Releases the approval still allows, from 1.
    pub uses_left: u32,
}

impl ApprovalRow {
    fn valid(&self) -> bool {
        valid_path(&self.project)
            && valid_scope(self.environment.as_deref())
            && self.seconds_left <= MAX_GRANT_LIFETIME
            && (1..=MAX_GRANT_USES).contains(&self.uses_left)
    }
}

/// How one request of this client ended, as the overview reports it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityOutcome {
    /// The person allowed it.
    Approved,
    /// A timed approval covered it without a prompt.
    Covered,
    Denied,
    Expired,
    Cancelled,
    /// The folder was in its quiet period after **Not now**.
    Declined,
    /// The desktop's limiter refused it, or the client was cooling down.
    Limited,
}

/// One recent request of this client: its kind, outcome, time and place. It has no
/// member for a program or an argument.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityRow {
    pub kind: RequestKind,
    pub outcome: ActivityOutcome,
    /// Seconds since the Unix epoch.
    pub time: u64,
    /// Absent for a Git credential request.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
}

impl ActivityRow {
    fn valid(&self) -> bool {
        self.time > 0 && valid_place(self.kind, self.project.as_deref(), self.environment.as_deref())
    }
}

/// This client is paused, by the desktop's limiter or by the person.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ClientPause {
    /// Seconds until the pause ends, from 1 to [`MAX_RETRY_AFTER`]. Absent when the
    /// person paused the client until they resume it.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub seconds_left: Option<u32>,
}

impl ClientPause {
    fn valid(&self) -> bool {
        self.seconds_left
            .is_none_or(|seconds| (1..=MAX_RETRY_AFTER).contains(&seconds))
    }
}

/// Why the desktop did not read one requested file. A reason never depends on whether a
/// value matched.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    /// Reading it would pass the scan's byte limit.
    TooLarge,
    /// It is not a regular file, or a part of its path is a link.
    NotAFile,
    Unreadable,
    Binary,
}

/// One requested path the desktop did not read, and why.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SkippedFile {
    pub path: String,
    pub reason: SkipReason,
}

// A project for every kind but a Git credential request, and an environment only with one.
fn valid_place(kind: RequestKind, project: Option<&str>, environment: Option<&str>) -> bool {
    match project {
        Some(project) => kind.has_project() && valid_path(project) && valid_scope(environment),
        None => !kind.has_project() && environment.is_none(),
    }
}

fn valid_listed_name(text: &str) -> bool {
    text.len() <= MAX_LISTED_NAME && valid_identifier(text)
}

// Arguments are shown on the approval card. Line breaks stay legal in them.
fn valid_argv(argv: &[String]) -> bool {
    argv.len() <= 128
        && argv
            .iter()
            .all(|arg| arg.len() <= 8192 && !arg.contains('\0') && !arg.chars().any(format_mark))
}

// The encoded length, or more than any budget when the value cannot be encoded.
fn encoded_len(value: &impl Serialize) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |text| text.len())
}

// Keep the leading rows that fit the count and the byte budget, counting one separator
// for each. Says whether any row was left out.
fn keep_fitting<T: Serialize>(rows: &mut Vec<T>, most: usize, bytes: &mut usize) -> bool {
    let mut kept = 0;
    for row in rows.iter().take(most) {
        let cost = encoded_len(row).saturating_add(1);
        if bytes.saturating_add(cost) > MAX_OVERVIEW_BYTES {
            break;
        }
        *bytes += cost;
        kept += 1;
    }
    let cut = kept < rows.len();
    rows.truncate(kept);
    cut
}

/// A successful response to a paired operation. Arbitrary secret values redact in Debug.
pub enum ResultBody {
    PairCode {
        code: String,
    },
    Paired {
        bearer: Bearer,
    },
    /// An empty acknowledgement: the answer to `launch_ack`, `launch_failed` and
    /// `fill_ack`, and the version 3 answer to `authenticate`.
    Authenticated,
    /// The version 4 answer to `authenticate`: the desktop's build identifier.
    Session {
        build: String,
    },
    Bindings {
        bindings: BTreeMap<String, BindingState>,
    },
    Released {
        env: BTreeMap<String, Secret>,
        release: Release,
        /// The use of the asking pairing, as the desktop holds it. On the wire only
        /// [`PairingUse::Agent`] is written, so an answer to a person's pairing is unchanged.
        pairing_use: PairingUse,
    },
    /// The answer to `list_projects`, in ascending project then environment order.
    Projects {
        projects: Vec<ListedEnvironment>,
        /// The desktop holds more rows than the answer carries.
        truncated: bool,
    },
    Ticket {
        ticket: String,
    },
    /// The answer to `redeem_fill`. It carries the fields its `prepare_fill` named, which
    /// the requester checks with [`FillFields::admits`].
    Login {
        username: Option<Secret>,
        password: Option<Secret>,
    },
    // @see docs/specs/320-approvals/spec.md [FR-6]
    // @see docs/specs/320-approvals/design.md [DES-SCOPE]
    /// The answer to `git_credential`, under its own `credential` member so that it is
    /// never read as a login answer, nor a login answer as this.
    Credential {
        username: Option<Secret>,
        password: Secret,
    },
    Workflow {
        status: String,
        conclusion: Option<String>,
        failed_job: Option<String>,
    },
    /// The desktop accepted a `show_project` request. Nothing was released.
    Shown,
    /// The answer to `describe`, in ascending key order.
    Described {
        keys: Vec<DescribedKey>,
    },
    /// The answer to `doctor_probe`. The broker answers a peer that has not
    /// authenticated with the protocol, the build and `paired: false` only, and this
    /// type refuses a vault or project state beside `paired: false`.
    Probe {
        /// The desktop's protocol version, always [`VERSION`] in a decoded answer.
        protocol: u8,
        build: String,
        /// Whether this connection authenticated as a pair.
        paired: bool,
        /// The use of this pairing. Only for a pair.
        pairing_use: Option<PairingUse>,
        /// Present exactly when `paired` is true.
        vault: Option<VaultState>,
        /// The state of the project the request named. Only for a pair, and only when the
        /// request named a project, which the requester checks.
        project: Option<ProjectState>,
    },
    /// The answer to `client_overview`, scoped to the asking pair. While no vault is
    /// unlocked it carries no request and no row. Build it with [`Self::overview`].
    Overview {
        vault: VaultState,
        /// Present when this client is paused.
        paused: Option<ClientPause>,
        waiting: Option<WaitingRequest>,
        approvals: Vec<ApprovalRow>,
        /// In ascending project then environment order, as `list_projects` orders them.
        projects: Vec<ListedEnvironment>,
        /// Newest first.
        recent: Vec<ActivityRow>,
        /// The desktop left out rows, or the waiting request, so the answer fits one message.
        truncated: bool,
    },
    /// The answer to an approved `scan_exact`. It is the same whether or not a value
    /// matched: matches are shown on the desktop only.
    Scanned {
        /// How many of the requested files the desktop read to the end.
        examined: u32,
        /// Requested paths the desktop did not read, in ascending path order.
        skipped: Vec<SkippedFile>,
        /// Whether a bound value was too short to compare.
        not_compared: bool,
    },
    /// The person confirmed a `worktree_offer`. Bindings for these aliases were copied
    /// from the source project to the folder.
    WorktreeOffer {
        source_project: String,
        /// In ascending order, each once.
        aliases: Vec<String>,
    },
    /// The bound project did not confirm the folder's claim, so no offer was made.
    NoOffer,
}

impl fmt::Debug for ResultBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::PairCode { .. } => "PairCode",
            Self::Paired { .. } => "Paired",
            Self::Authenticated => "Authenticated",
            Self::Session { .. } => "Session",
            Self::Bindings { .. } => "Bindings",
            Self::Released { .. } => "Released",
            Self::Projects { .. } => "Projects",
            Self::Ticket { .. } => "Ticket",
            Self::Login { .. } => "Login",
            Self::Credential { .. } => "Credential",
            Self::Workflow { .. } => "Workflow",
            Self::Shown => "Shown",
            Self::Described { .. } => "Described",
            Self::Probe { .. } => "Probe",
            Self::Overview { .. } => "Overview",
            Self::Scanned { .. } => "Scanned",
            Self::WorktreeOffer { .. } => "WorktreeOffer",
            Self::NoOffer => "NoOffer",
        })
    }
}

impl ResultBody {
    /// Build a `list_projects` answer that fits the protocol's bounds. Sorts the rows and
    /// each row's declarations, keeps the leading rows that fit in
    /// [`MAX_LISTED_ENVIRONMENTS`] and [`MAX_LIST_BYTES`], and sets `truncated` when any
    /// row was left out. [`Reply::success`] still refuses a row that is itself invalid.
    #[must_use]
    pub fn projects(mut rows: Vec<ListedEnvironment>) -> Self {
        rows.sort_by(|a, b| a.order().cmp(&b.order()));
        let mut bytes = 0;
        let mut kept = 0;
        for row in &mut rows {
            row.aliases.sort_by(|a, b| a.key.cmp(&b.key));
            // One byte for the separator. A row that cannot be encoded ends the list.
            bytes += serde_json::to_vec(row).map_or(MAX_LIST_BYTES + 1, |text| text.len() + 1);
            if kept == MAX_LISTED_ENVIRONMENTS || bytes > MAX_LIST_BYTES {
                break;
            }
            kept += 1;
        }
        let truncated = kept < rows.len();
        rows.truncate(kept);
        Self::Projects {
            projects: rows,
            truncated,
        }
    }

    // @see docs/specs/300-local-access/spec.md [FR-4]
    // @see docs/specs/300-local-access/design.md [DES-STATUS]
    /// Build a `client_overview` answer that fits one message. Drops every row while no
    /// vault is unlocked, sorts the projects as `list_projects` does and the activity
    /// newest first, then keeps the waiting request and the leading approvals, projects
    /// and activity rows that fit the count bounds and [`MAX_OVERVIEW_BYTES`]. Sets
    /// `truncated` when anything was left out. [`Reply::success`] still refuses a row that
    /// is itself invalid.
    #[must_use]
    pub fn overview(
        vault: VaultState,
        paused: Option<ClientPause>,
        mut waiting: Option<WaitingRequest>,
        mut approvals: Vec<ApprovalRow>,
        mut projects: Vec<ListedEnvironment>,
        mut recent: Vec<ActivityRow>,
    ) -> Self {
        if vault != VaultState::Unlocked {
            waiting = None;
            approvals.clear();
            projects.clear();
            recent.clear();
        }
        projects.sort_by(|a, b| a.order().cmp(&b.order()));
        for row in &mut projects {
            row.aliases.sort_by(|a, b| a.key.cmp(&b.key));
        }
        recent.sort_by_key(|row| std::cmp::Reverse(row.time));
        // The members every answer has, with `truncated` at its longer spelling.
        let mut bytes = encoded_len(&Self::Overview {
            vault,
            paused: paused.clone(),
            waiting: None,
            approvals: Vec::new(),
            projects: Vec::new(),
            recent: Vec::new(),
            truncated: false,
        });
        let mut truncated = false;
        if let Some(request) = &waiting {
            let cost = encoded_len(request).saturating_add(r#","waiting":"#.len());
            if bytes.saturating_add(cost) > MAX_OVERVIEW_BYTES {
                waiting = None;
                truncated = true;
            } else {
                bytes += cost;
            }
        }
        truncated |= keep_fitting(&mut approvals, MAX_OVERVIEW_APPROVALS, &mut bytes);
        truncated |= keep_fitting(&mut projects, MAX_OVERVIEW_PROJECTS, &mut bytes);
        truncated |= keep_fitting(&mut recent, MAX_OVERVIEW_ACTIVITY, &mut bytes);
        Self::Overview {
            vault,
            paused,
            waiting,
            approvals,
            projects,
            recent,
            truncated,
        }
    }

    fn valid(&self) -> bool {
        match self {
            Self::PairCode { code } => valid_code(code),
            Self::Session { build } => valid_build(build),
            // A step with no field has nothing to fill.
            Self::Login { username, password } => username.is_some() || password.is_some(),
            Self::Described { keys } => {
                keys.len() <= crate::template::MAX_KEYS
                    && keys.iter().all(DescribedKey::valid)
                    && keys.windows(2).all(|pair| pair[0].name < pair[1].name)
            }
            // An unpaired peer learns nothing about the vault or a project.
            Self::Probe {
                protocol,
                build,
                paired,
                pairing_use,
                vault,
                project,
            } => {
                *protocol == VERSION
                    && valid_build(build)
                    && vault.is_some() == *paired
                    && (*paired || (project.is_none() && pairing_use.is_none()))
            }
            Self::Overview {
                vault,
                paused,
                waiting,
                approvals,
                projects,
                recent,
                truncated: _,
            } => {
                // While no vault is unlocked the answer carries no request and no row.
                let empty = waiting.is_none() && approvals.is_empty() && projects.is_empty() && recent.is_empty();
                (*vault == VaultState::Unlocked || empty)
                    && paused.as_ref().is_none_or(ClientPause::valid)
                    && waiting.as_ref().is_none_or(WaitingRequest::valid)
                    && approvals.len() <= MAX_OVERVIEW_APPROVALS
                    && approvals.iter().all(ApprovalRow::valid)
                    && projects.len() <= MAX_OVERVIEW_PROJECTS
                    && projects.iter().all(ListedEnvironment::valid)
                    && projects.windows(2).all(|pair| pair[0].order() < pair[1].order())
                    && recent.len() <= MAX_OVERVIEW_ACTIVITY
                    && recent.iter().all(ActivityRow::valid)
                    && recent.windows(2).all(|pair| pair[0].time >= pair[1].time)
            }
            Self::Scanned { examined, skipped, .. } => {
                usize::try_from(*examined)
                    .is_ok_and(|examined| examined.saturating_add(skipped.len()) <= MAX_SCAN_PATHS)
                    && skipped.iter().all(|file| valid_relative_path(&file.path))
                    && skipped.windows(2).all(|pair| pair[0].path < pair[1].path)
            }
            Self::WorktreeOffer {
                source_project,
                aliases,
            } => {
                valid_path(source_project)
                    && (1..=MAX_LISTED_ALIASES).contains(&aliases.len())
                    && aliases.iter().all(|alias| valid_listed_name(alias))
                    && aliases.windows(2).all(|pair| pair[0] < pair[1])
            }
            Self::Bindings { bindings } => bindings.len() <= 128 && bindings.keys().all(|k| valid_identifier(k)),
            Self::Released { env, release, .. } => {
                release.valid()
                    && env.len() <= 128
                    && env
                        .iter()
                        .all(|(k, v)| valid_identifier(k) && !v.expose().contains('\0'))
            }
            Self::Projects { projects, .. } => {
                projects.len() <= MAX_LISTED_ENVIRONMENTS
                    && projects.iter().all(ListedEnvironment::valid)
                    && projects.windows(2).all(|pair| pair[0].order() < pair[1].order())
            }
            Self::Ticket { ticket } => valid_ticket(ticket),
            Self::Workflow {
                status,
                conclusion,
                failed_job,
            } => {
                valid_id(status)
                    && conclusion.as_deref().is_none_or(valid_id)
                    && failed_job
                        .as_ref()
                        .is_none_or(|name| name.len() <= 256 && !name.chars().any(char::is_control))
            }
            Self::Paired { .. } | Self::Authenticated | Self::Shown | Self::NoOffer | Self::Credential { .. } => true,
        }
    }
}

impl Serialize for ResultBody {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        match self {
            Self::PairCode { code } => m.serialize_entry("code", code)?,
            Self::Paired { bearer } => m.serialize_entry("bearer", bearer)?,
            Self::Authenticated => {}
            Self::Session { build } => m.serialize_entry("build", build)?,
            Self::Bindings { bindings } => m.serialize_entry("bindings", bindings)?,
            Self::Released {
                env,
                release,
                pairing_use,
            } => {
                m.serialize_entry("env", env)?;
                if *pairing_use == PairingUse::Agent {
                    m.serialize_entry("pairing_use", pairing_use)?;
                }
                match *release {
                    Release::Approved => m.serialize_entry("release", &Basis::Approved)?,
                    Release::Granted {
                        expires_at,
                        used,
                        use_limit,
                    } => {
                        m.serialize_entry("release", &Basis::Granted)?;
                        m.serialize_entry("expires_at", &expires_at)?;
                        m.serialize_entry("use", &used)?;
                        m.serialize_entry("use_limit", &use_limit)?;
                    }
                }
            }
            Self::Projects { projects, truncated } => {
                m.serialize_entry("projects", projects)?;
                m.serialize_entry("truncated", truncated)?;
            }
            Self::Ticket { ticket } => m.serialize_entry("ticket", ticket)?,
            // A field the step does not show is absent, never null.
            Self::Login { username, password } => {
                if let Some(username) = username {
                    m.serialize_entry("username", username)?;
                }
                if let Some(password) = password {
                    m.serialize_entry("password", password)?;
                }
            }
            Self::Credential { username, password } => m.serialize_entry(
                "credential",
                &CredentialFields {
                    username: username.as_ref(),
                    password,
                },
            )?,
            Self::Workflow {
                status,
                conclusion,
                failed_job,
            } => {
                m.serialize_entry("status", status)?;
                m.serialize_entry("conclusion", conclusion)?;
                if let Some(job) = failed_job {
                    m.serialize_entry("failed_job", job)?;
                }
            }
            Self::Shown => m.serialize_entry("shown", &true)?,
            Self::Described { keys } => m.serialize_entry("keys", keys)?,
            Self::Probe {
                protocol,
                build,
                paired,
                pairing_use,
                vault,
                project,
            } => {
                m.serialize_entry("protocol", protocol)?;
                m.serialize_entry("build", build)?;
                m.serialize_entry("paired", paired)?;
                if let Some(pairing_use) = pairing_use {
                    m.serialize_entry("pairing_use", pairing_use)?;
                }
                if let Some(vault) = vault {
                    m.serialize_entry("vault", vault)?;
                }
                if let Some(project) = project {
                    m.serialize_entry("project", project)?;
                }
            }
            Self::Overview {
                vault,
                paused,
                waiting,
                approvals,
                projects,
                recent,
                truncated,
            } => {
                m.serialize_entry("vault", vault)?;
                if let Some(paused) = paused {
                    m.serialize_entry("paused", paused)?;
                }
                if let Some(waiting) = waiting {
                    m.serialize_entry("waiting", waiting)?;
                }
                m.serialize_entry("approvals", approvals)?;
                m.serialize_entry("projects", projects)?;
                m.serialize_entry("recent", recent)?;
                m.serialize_entry("truncated", truncated)?;
            }
            Self::Scanned {
                examined,
                skipped,
                not_compared,
            } => {
                m.serialize_entry("examined", examined)?;
                m.serialize_entry("skipped", skipped)?;
                m.serialize_entry("not_compared", not_compared)?;
            }
            Self::WorktreeOffer {
                source_project,
                aliases,
            } => {
                m.serialize_entry("source_project", source_project)?;
                m.serialize_entry("aliases", aliases)?;
            }
            Self::NoOffer => m.serialize_entry("no_offer", &true)?,
        }
        m.end()
    }
}

#[derive(Serialize)]
struct CredentialFields<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    username: Option<&'a Secret>,
    password: &'a Secret,
}

// The `credential` member of a Git credential answer. A user name is optional, a
// password is not, and nothing else is accepted.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InCredential {
    #[serde(default, deserialize_with = "present")]
    username: Option<Secret>,
    password: Secret,
}

/// The result or error associated with an authenticated connection's request.
#[derive(Debug)]
pub enum Outcome {
    Success(ResultBody),
    Failure(Code),
}

/// A versioned response with a connection-local request ID.
#[derive(Debug)]
pub struct Reply {
    id: String,
    outcome: Outcome,
    retry_after_s: Option<u32>,
    supported: Option<u32>,
}

impl Reply {
    /// Build a successful response.
    ///
    /// # Errors
    /// Returns an error for an invalid ID or result.
    pub fn success(id: &str, body: ResultBody) -> io::Result<Self> {
        if !valid_id(id) || !body.valid() {
            return Err(invalid());
        }
        Ok(Self {
            id: id.to_owned(),
            outcome: Outcome::Success(body),
            retry_after_s: None,
            supported: None,
        })
    }

    /// Build a failure response.
    ///
    /// # Errors
    /// Returns an error for an invalid ID, and for a code that must state how long to
    /// wait: build that with [`Self::retry`].
    pub fn failure(id: &str, code: Code) -> io::Result<Self> {
        if !valid_id(id) || code.needs_retry_after() {
            return Err(invalid());
        }
        Ok(Self {
            id: id.to_owned(),
            outcome: Outcome::Failure(code),
            retry_after_s: None,
            supported: None,
        })
    }

    // @see docs/specs/320-approvals/spec.md [FR-5]
    // @see docs/specs/320-approvals/design.md [DES-LIMIT]
    // @see docs/specs/310-project-bindings/spec.md [FR-2]
    // @see docs/specs/310-project-bindings/design.md [DES-ADD]
    /// Build a `declined`, `client_limited` or `cooling_down` response with the seconds
    /// until the client may ask again.
    ///
    /// # Errors
    /// Returns an error for an invalid ID, a code that states no wait, or a wait outside
    /// 1 to [`MAX_RETRY_AFTER`] seconds.
    pub fn retry(id: &str, code: Code, retry_after_s: u32) -> io::Result<Self> {
        if !valid_id(id) || !code.needs_retry_after() || !(1..=MAX_RETRY_AFTER).contains(&retry_after_s) {
            return Err(invalid());
        }
        Ok(Self {
            id: id.to_owned(),
            outcome: Outcome::Failure(code),
            retry_after_s: Some(retry_after_s),
            supported: None,
        })
    }

    /// Seconds to wait before asking again. Present exactly when the failure code is one
    /// for which [`Code::needs_retry_after`] holds.
    pub fn retry_after_s(&self) -> Option<u32> {
        self.retry_after_s
    }

    // @see docs/specs/300-local-access/spec.md [FR-3]
    // @see docs/specs/300-local-access/design.md [DES-WIRE]
    /// The version the answering side speaks, in an `unsupported_version` refusal from a
    /// peer at version 4 or later. Absent from a version 3 or older peer, which is then
    /// older than this client, so a client can name both versions or say which is older.
    pub fn supported(&self) -> Option<u32> {
        self.supported
    }

    /// Connection-local request ID.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Borrow the response body.
    pub fn outcome(&self) -> &Outcome {
        &self.outcome
    }

    /// Take ownership of the response body.
    pub fn into_outcome(self) -> Outcome {
        self.outcome
    }
}

#[derive(Serialize)]
struct OutReply<'a> {
    v: u8,
    id: &'a str,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<&'a ResultBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<Code>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after_s: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    supported: Option<u32>,
}

// Distinguish a missing field from explicit null on this closed wire format.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InResult {
    #[serde(default, deserialize_with = "present")]
    aliases: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present")]
    approvals: Option<Vec<ApprovalRow>>,
    #[serde(default, deserialize_with = "present")]
    bearer: Option<Bearer>,
    #[serde(default, deserialize_with = "present")]
    bindings: Option<UniqueMap<BindingState>>,
    #[serde(default, deserialize_with = "present")]
    build: Option<String>,
    #[serde(default, deserialize_with = "present")]
    code: Option<String>,
    #[serde(default, deserialize_with = "present")]
    conclusion: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    credential: Option<InCredential>,
    #[serde(default, deserialize_with = "present")]
    env: Option<UniqueMap<Secret>>,
    #[serde(default, deserialize_with = "present")]
    examined: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    expires_at: Option<u64>,
    #[serde(default, deserialize_with = "present")]
    failed_job: Option<String>,
    #[serde(default, deserialize_with = "present")]
    keys: Option<Vec<DescribedKey>>,
    #[serde(default, deserialize_with = "present")]
    no_offer: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    not_compared: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    paired: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pairing_use: Option<PairingUse>,
    #[serde(default, deserialize_with = "present")]
    password: Option<Secret>,
    #[serde(default, deserialize_with = "present")]
    paused: Option<ClientPause>,
    #[serde(default, deserialize_with = "present")]
    project: Option<ProjectState>,
    #[serde(default, deserialize_with = "present")]
    projects: Option<Vec<ListedEnvironment>>,
    #[serde(default, deserialize_with = "present")]
    protocol: Option<u8>,
    #[serde(default, deserialize_with = "present")]
    recent: Option<Vec<ActivityRow>>,
    #[serde(default, deserialize_with = "present")]
    release: Option<Basis>,
    #[serde(default, deserialize_with = "present")]
    shown: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    skipped: Option<Vec<SkippedFile>>,
    #[serde(default, deserialize_with = "present")]
    source_project: Option<String>,
    #[serde(default, deserialize_with = "present")]
    status: Option<String>,
    #[serde(default, deserialize_with = "present")]
    ticket: Option<String>,
    #[serde(default, deserialize_with = "present")]
    truncated: Option<bool>,
    #[serde(default, deserialize_with = "present", rename = "use")]
    used: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    use_limit: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    username: Option<Secret>,
    #[serde(default, deserialize_with = "present")]
    vault: Option<VaultState>,
    #[serde(default, deserialize_with = "present")]
    waiting: Option<WaitingRequest>,
}

// Whether a set of members holds every required one and no member outside both lists.
fn fits(members: &[&str], required: &[&str], optional: &[&str]) -> bool {
    required.iter().all(|member| members.contains(member))
        && members
            .iter()
            .all(|member| required.contains(member) || optional.contains(member))
}

// A member the shape match below found present.
fn some<T>(member: Option<T>) -> io::Result<T> {
    member.ok_or_else(invalid)
}

impl InResult {
    /// Name the answer by the exact set of members it carries. A reply is read without
    /// its request, so each answer has a set no other answer shares, and any other set,
    /// a member too many included, is refused.
    fn finish(self) -> io::Result<ResultBody> {
        let Self {
            aliases,
            approvals,
            bearer,
            bindings,
            build,
            code,
            conclusion,
            credential,
            env,
            examined,
            expires_at,
            failed_job,
            keys,
            no_offer,
            not_compared,
            paired,
            pairing_use,
            password,
            paused,
            project,
            projects,
            protocol,
            recent,
            release,
            shown,
            skipped,
            source_project,
            status,
            ticket,
            truncated,
            used,
            use_limit,
            username,
            vault,
            waiting,
        } = self;
        // In member name order, so each pattern below lists its members alphabetically.
        let shape: Vec<&str> = [
            ("aliases", aliases.is_some()),
            ("approvals", approvals.is_some()),
            ("bearer", bearer.is_some()),
            ("bindings", bindings.is_some()),
            ("build", build.is_some()),
            ("code", code.is_some()),
            ("conclusion", conclusion.is_some()),
            ("credential", credential.is_some()),
            ("env", env.is_some()),
            ("examined", examined.is_some()),
            ("expires_at", expires_at.is_some()),
            ("failed_job", failed_job.is_some()),
            ("keys", keys.is_some()),
            ("no_offer", no_offer.is_some()),
            ("not_compared", not_compared.is_some()),
            ("paired", paired.is_some()),
            ("pairing_use", pairing_use.is_some()),
            ("password", password.is_some()),
            ("paused", paused.is_some()),
            ("project", project.is_some()),
            ("projects", projects.is_some()),
            ("protocol", protocol.is_some()),
            ("recent", recent.is_some()),
            ("release", release.is_some()),
            ("shown", shown.is_some()),
            ("skipped", skipped.is_some()),
            ("source_project", source_project.is_some()),
            ("status", status.is_some()),
            ("ticket", ticket.is_some()),
            ("truncated", truncated.is_some()),
            ("use", used.is_some()),
            ("use_limit", use_limit.is_some()),
            ("username", username.is_some()),
            ("vault", vault.is_some()),
            ("waiting", waiting.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, present)| present.then_some(name))
        .collect();
        // A launch answer names the use only when it is an agent's.
        let released_to = || match pairing_use {
            None => Ok(PairingUse::Person),
            Some(PairingUse::Agent) => Ok(PairingUse::Agent),
            Some(PairingUse::Person) => Err(invalid()),
        };
        Ok(match shape.as_slice() {
            [] => ResultBody::Authenticated,
            ["bearer"] => ResultBody::Paired { bearer: some(bearer)? },
            ["bindings"] => ResultBody::Bindings {
                bindings: some(bindings)?.0,
            },
            ["build"] => ResultBody::Session { build: some(build)? },
            ["code"] => ResultBody::PairCode { code: some(code)? },
            // A basis belongs to `env` alone, and the grant facts to `granted` alone.
            ["env", "release"] | ["env", "pairing_use", "release"] => match some(release)? {
                Basis::Approved => ResultBody::Released {
                    env: some(env)?.0,
                    release: Release::Approved,
                    pairing_use: released_to()?,
                },
                Basis::Granted => return Err(invalid()),
            },
            ["env", "expires_at", "release", "use", "use_limit"]
            | ["env", "expires_at", "pairing_use", "release", "use", "use_limit"] => match some(release)? {
                Basis::Granted => ResultBody::Released {
                    env: some(env)?.0,
                    release: Release::Granted {
                        expires_at: some(expires_at)?,
                        used: some(used)?,
                        use_limit: some(use_limit)?,
                    },
                    pairing_use: released_to()?,
                },
                Basis::Approved => return Err(invalid()),
            },
            ["projects", "truncated"] => ResultBody::Projects {
                projects: some(projects)?,
                truncated: some(truncated)?,
            },
            // `shown` and `no_offer` are markers, so only `true` alone is a result.
            ["shown"] if shown == Some(true) => ResultBody::Shown,
            ["no_offer"] if no_offer == Some(true) => ResultBody::NoOffer,
            ["ticket"] => ResultBody::Ticket { ticket: some(ticket)? },
            ["password" | "username"] | ["password", "username"] => ResultBody::Login { username, password },
            ["conclusion", "status"] | ["conclusion", "failed_job", "status"] => ResultBody::Workflow {
                status: some(status)?,
                conclusion: some(conclusion)?,
                failed_job,
            },
            ["keys"] => ResultBody::Described { keys: some(keys)? },
            ["credential"] => {
                let InCredential { username, password } = some(credential)?;
                ResultBody::Credential { username, password }
            }
            members
                if fits(
                    members,
                    &["build", "paired", "protocol"],
                    &["pairing_use", "project", "vault"],
                ) =>
            {
                ResultBody::Probe {
                    protocol: some(protocol)?,
                    build: some(build)?,
                    paired: some(paired)?,
                    pairing_use,
                    vault,
                    project,
                }
            }
            members
                if fits(
                    members,
                    &["approvals", "projects", "recent", "truncated", "vault"],
                    &["paused", "waiting"],
                ) =>
            {
                ResultBody::Overview {
                    vault: some(vault)?,
                    paused,
                    waiting,
                    approvals: some(approvals)?,
                    projects: some(projects)?,
                    recent: some(recent)?,
                    truncated: some(truncated)?,
                }
            }
            ["examined", "not_compared", "skipped"] => ResultBody::Scanned {
                examined: some(examined)?,
                skipped: some(skipped)?,
                not_compared: some(not_compared)?,
            },
            ["aliases", "source_project"] => ResultBody::WorktreeOffer {
                source_project: some(source_project)?,
                aliases: some(aliases)?,
            },
            _ => return Err(invalid()),
        })
    }
}

// A duplicate environment key must never silently override the first declaration.
struct UniqueMap<T>(BTreeMap<String, T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for UniqueMap<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visitor<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Visitor<T> {
            type Value = UniqueMap<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a bounded map of unique keys")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut result = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if result.len() >= 128 || !valid_identifier(&key) || result.contains_key(&key) {
                        return Err(serde::de::Error::custom("invalid key"));
                    }
                    result.insert(key, map.next_value()?);
                }
                Ok(UniqueMap(result))
            }
        }
        d.deserialize_map(Visitor(std::marker::PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InReply {
    v: u8,
    id: String,
    ok: bool,
    #[serde(default, deserialize_with = "present")]
    result: Option<InResult>,
    #[serde(default, deserialize_with = "present")]
    code: Option<Code>,
    #[serde(default, deserialize_with = "present")]
    retry_after_s: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    supported: Option<u32>,
}

/// One received frame, as seen by a broker.
#[derive(Debug)]
pub enum Incoming {
    Request(Request),
    /// A well-formed envelope in another protocol version. Nothing else was decoded.
    /// Answer with [`write_unsupported_version`] and close the connection.
    UnsupportedVersion {
        id: String,
        version: u32,
    },
}

// Only the envelope of a frame whose version this build cannot decode.
#[derive(Deserialize)]
struct Envelope {
    v: u32,
    id: String,
}

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
/// Receive one frame for a broker. Call after checking the transport peer.
///
/// # Errors
/// Returns a content-free error on invalid JSON, framing or parameters, and on a frame
/// in another version whose envelope has no usable request ID.
pub fn read_incoming(reader: &mut impl Read) -> io::Result<Incoming> {
    let frame = read_frame(reader)?;
    // Read the version first. A later version may change any other field, and the strict
    // decoder would report that as a malformed message.
    let envelope: Envelope = serde_json::from_slice(&frame).map_err(|_| invalid())?;
    if envelope.v != u32::from(VERSION) {
        if !valid_id(&envelope.id) {
            return Err(invalid());
        }
        return Ok(Incoming::UnsupportedVersion {
            id: envelope.id,
            version: envelope.v,
        });
    }
    let request: Request = serde_json::from_slice(&frame).map_err(|_| invalid())?;
    if request.v != VERSION || !valid_id(&request.id) || !request.operation.valid() {
        return Err(invalid());
    }
    Ok(Incoming::Request(request))
}

/// Receive and validate one request. Call after checking the transport peer.
///
/// # Errors
/// Returns a content-free error on invalid JSON, version, framing or parameters.
pub fn read_request(reader: &mut impl Read) -> io::Result<Request> {
    match read_incoming(reader)? {
        Incoming::Request(request) => Ok(request),
        Incoming::UnsupportedVersion { .. } => Err(invalid()),
    }
}

#[derive(Serialize)]
struct VersionRefusal<'a> {
    v: u32,
    id: &'a str,
    ok: bool,
    code: Code,
    #[serde(skip_serializing_if = "Option::is_none")]
    supported: Option<u32>,
}

/// The first version whose clients read `supported` in a version refusal.
const NAMES_SUPPORTED_FROM: u32 = 4;

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
/// Tell a client in another protocol version why its request was refused.
///
/// The envelope repeats the client's own version, because a client discards a reply
/// in any version but its own. A client at version 4 or later also receives
/// `supported`, this side's version, so it can name both. A client at version 3 or
/// older receives the exact shape it was built to read: it refuses any unknown member.
///
/// # Errors
/// Returns an error for an invalid ID or when writing fails.
pub fn write_unsupported_version(writer: &mut impl Write, id: &str, version: u32) -> io::Result<()> {
    if !valid_id(id) {
        return Err(invalid());
    }
    write_frame(
        writer,
        &VersionRefusal {
            v: version,
            id,
            ok: false,
            code: Code::UnsupportedVersion,
            supported: (version >= NAMES_SUPPORTED_FROM).then_some(u32::from(VERSION)),
        },
    )
}

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
/// Send one request. On I/O failure discard the connection.
///
/// # Errors
/// Returns an error for an invalid request, an oversized frame or a write failure.
pub fn write_request(writer: &mut impl Write, request: &Request) -> io::Result<()> {
    // Deserializing a Request directly can bypass its constructor.
    if request.v != VERSION || !valid_id(&request.id) || !request.operation.valid() {
        return Err(invalid());
    }
    write_frame(writer, request)
}

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
/// Receive one typed reply. The caller must verify its ID and expected operation.
///
/// # Errors
/// Returns a content-free error on malformed, inconsistent or oversized replies.
pub fn read_reply(reader: &mut impl Read) -> io::Result<Reply> {
    let frame = read_frame(reader)?;
    let reply: InReply = serde_json::from_slice(&frame).map_err(|_| invalid())?;
    if reply.v != VERSION {
        return Err(invalid());
    }
    // A wait belongs to the codes that state one, and they never come without it. A
    // supported version belongs to a version refusal alone, and names another version.
    match (reply.ok, reply.result, reply.code, reply.retry_after_s, reply.supported) {
        (false, None, Some(code), None, None) => Reply::failure(&reply.id, code),
        (false, None, Some(Code::UnsupportedVersion), None, Some(supported))
            if supported >= NAMES_SUPPORTED_FROM && supported != u32::from(VERSION) =>
        {
            Ok(Reply {
                supported: Some(supported),
                ..Reply::failure(&reply.id, Code::UnsupportedVersion)?
            })
        }
        (false, None, Some(code), Some(seconds), None) => Reply::retry(&reply.id, code, seconds),
        (true, Some(result), None, None, None) => Reply::success(&reply.id, result.finish()?),
        _ => Err(invalid()),
    }
}

/// Send one typed reply. On I/O failure discard the connection.
///
/// # Errors
/// Returns an error if the frame exceeds the protocol limit or writing fails.
pub fn write_reply(writer: &mut impl Write, reply: &Reply) -> io::Result<()> {
    let (result, code) = match &reply.outcome {
        Outcome::Success(body) => (Some(body), None),
        Outcome::Failure(code) => (None, Some(*code)),
    };
    write_frame(
        writer,
        &OutReply {
            v: VERSION,
            id: &reply.id,
            ok: result.is_some(),
            result,
            code,
            retry_after_s: reply.retry_after_s,
            supported: reply.supported,
        },
    )
}

fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn valid_code(code: &str) -> bool {
    code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit())
}

fn invalid() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "invalid local protocol message")
}

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
fn read_frame(reader: &mut impl Read) -> io::Result<Zeroizing<Vec<u8>>> {
    let mut header = [0u8; 4];
    reader.read_exact(&mut header)?;
    let len = u32::from_le_bytes(header) as usize;
    if !(1..=MAX_FRAME).contains(&len) {
        return Err(invalid());
    }
    let mut bytes = Zeroizing::new(vec![0; len]);
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

struct FrameBuffer(Zeroizing<Vec<u8>>);

impl Write for FrameBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_FRAME - self.0.len() {
            return Err(invalid());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn write_frame(writer: &mut impl Write, fields: &impl Serialize) -> io::Result<()> {
    // Allocate once so a serialization buffer containing bearer material cannot
    // leave older allocations behind when the vector grows.
    let mut body = FrameBuffer(Zeroizing::new(Vec::with_capacity(MAX_FRAME)));
    serde_json::to_writer(&mut body, fields).map_err(|_| invalid())?;
    let len = u32::try_from(body.0.len()).map_err(|_| invalid())?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&body.0)?;
    writer.flush()
}
