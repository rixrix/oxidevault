//! Bounded v3 local-broker messages. OS peer checks precede this layer. Pairing,
//! connection state, replay checks and user approval belong to the desktop broker.
//!
//! Version 2 added `show_project`, its `shown` result and an optional `environment` on
//! `check_bindings`, `launch` and `show_project`. Version 3 adds an optional client
//! `label` on `pair_begin`, the `list_projects` request with its bounded `projects`
//! result, and a `release` basis on every `launch` answer. A request in any other
//! version is answered with `unsupported_version` in the requester's own envelope version.
//!
//! A grant exists only inside the desktop. No request creates, extends, lists, marks or
//! names one, and a `launch` answer reports a grant's end time and use number without
//! any identifier a client could present later.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;

use serde::ser::SerializeMap as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroizing;

use crate::template::{valid_client_label, valid_environment, valid_identifier};

/// Maximum encoded JSON payload, excluding its 4-byte little-endian length.
pub const MAX_FRAME: usize = 64 * 1024;
/// Version carried by every request and reply envelope.
pub const VERSION: u8 = 3;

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
    },
    PairConfirm {
        code: String,
    },
    Authenticate {
        role: Role,
        bearer: Bearer,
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
    },
    RedeemFill {
        ticket: String,
    },
    FillAck {
        ticket: String,
        receipt: Receipt,
        outcome: FillOutcome,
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
        })
    }
}

impl Operation {
    /// The pair role a broker must have authenticated before it serves this request.
    /// `None` for the requests that establish a pair or a session.
    #[must_use]
    pub fn required_role(&self) -> Option<Role> {
        match self {
            Self::PairBegin { .. } | Self::PairConfirm { .. } | Self::Authenticate { .. } => None,
            Self::CheckBindings { .. }
            | Self::ShowProject { .. }
            | Self::ListProjects {}
            | Self::Launch { .. }
            | Self::LaunchAck { .. }
            | Self::LaunchFailed { .. }
            | Self::WorkflowStatus { .. } => Some(Role::Terminal),
            Self::PrepareFill { .. } | Self::RedeemFill { .. } | Self::FillAck { .. } => Some(Role::Browser),
        }
    }

    fn valid(&self) -> bool {
        match self {
            Self::Authenticate { .. } | Self::ListProjects {} => true,
            Self::PairBegin { label, .. } => label.as_deref().is_none_or(valid_client_label),
            Self::PairConfirm { code } => valid_code(code),
            Self::CheckBindings { project, environment } | Self::ShowProject { project, environment } => {
                valid_path(project) && valid_scope(environment.as_deref())
            }
            Self::Launch {
                project,
                environment,
                executable,
                argv,
            } => {
                valid_path(project)
                    && valid_scope(environment.as_deref())
                    && valid_path(executable)
                    && argv.len() <= 128
                    // Arguments are shown on the approval card. Line breaks stay legal in them.
                    && argv
                        .iter()
                        .all(|arg| arg.len() <= 8192 && !arg.contains('\0') && !arg.chars().any(format_mark))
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
    /// Returns an error for invalid ID, comparison code, project path or environment name.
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
        let name = |text: &str| text.len() <= MAX_LISTED_NAME && valid_identifier(text);
        valid_path(&self.project)
            && valid_scope(self.environment.as_deref())
            && self.aliases.len() <= MAX_LISTED_ALIASES
            && self.aliases.iter().all(|alias| name(&alias.name) && name(&alias.key))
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

/// A successful response to a paired operation. Arbitrary secret values redact in Debug.
pub enum ResultBody {
    PairCode {
        code: String,
    },
    Paired {
        bearer: Bearer,
    },
    Authenticated,
    Bindings {
        bindings: BTreeMap<String, BindingState>,
    },
    Released {
        env: BTreeMap<String, Secret>,
        release: Release,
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
    Login {
        username: Secret,
        password: Secret,
    },
    Workflow {
        status: String,
        conclusion: Option<String>,
        failed_job: Option<String>,
    },
    /// The desktop accepted a `show_project` request. Nothing was released.
    Shown,
}

impl fmt::Debug for ResultBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::PairCode { .. } => "PairCode",
            Self::Paired { .. } => "Paired",
            Self::Authenticated => "Authenticated",
            Self::Bindings { .. } => "Bindings",
            Self::Released { .. } => "Released",
            Self::Projects { .. } => "Projects",
            Self::Ticket { .. } => "Ticket",
            Self::Login { .. } => "Login",
            Self::Workflow { .. } => "Workflow",
            Self::Shown => "Shown",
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

    fn valid(&self) -> bool {
        match self {
            Self::PairCode { code } => valid_code(code),
            Self::Bindings { bindings } => bindings.len() <= 128 && bindings.keys().all(|k| valid_identifier(k)),
            Self::Released { env, release } => {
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
            Self::Login { .. } | Self::Paired { .. } | Self::Authenticated | Self::Shown => true,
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
            Self::Bindings { bindings } => m.serialize_entry("bindings", bindings)?,
            Self::Released { env, release } => {
                m.serialize_entry("env", env)?;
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
            Self::Login { username, password } => {
                m.serialize_entry("username", username)?;
                m.serialize_entry("password", password)?;
            }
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
        }
        m.end()
    }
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
        })
    }

    /// Build a failure response.
    ///
    /// # Errors
    /// Returns an error for an invalid ID.
    pub fn failure(id: &str, code: Code) -> io::Result<Self> {
        if !valid_id(id) {
            return Err(invalid());
        }
        Ok(Self {
            id: id.to_owned(),
            outcome: Outcome::Failure(code),
        })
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
}

// Distinguish a missing field from explicit null on this closed wire format.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InResult {
    #[serde(default, deserialize_with = "present")]
    code: Option<String>,
    #[serde(default, deserialize_with = "present")]
    bearer: Option<Bearer>,
    #[serde(default, deserialize_with = "present")]
    bindings: Option<UniqueMap<BindingState>>,
    #[serde(default, deserialize_with = "present")]
    env: Option<UniqueMap<Secret>>,
    #[serde(default, deserialize_with = "present")]
    ticket: Option<String>,
    #[serde(default, deserialize_with = "present")]
    username: Option<Secret>,
    #[serde(default, deserialize_with = "present")]
    password: Option<Secret>,
    #[serde(default, deserialize_with = "present")]
    status: Option<String>,
    #[serde(default, deserialize_with = "present")]
    conclusion: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    failed_job: Option<String>,
    #[serde(default, deserialize_with = "present")]
    shown: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    release: Option<Basis>,
    #[serde(default, deserialize_with = "present")]
    expires_at: Option<u64>,
    #[serde(default, deserialize_with = "present", rename = "use")]
    used: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    use_limit: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    projects: Option<Vec<ListedEnvironment>>,
    #[serde(default, deserialize_with = "present")]
    truncated: Option<bool>,
}

impl InResult {
    fn finish(self) -> io::Result<ResultBody> {
        let Self {
            code,
            bearer,
            bindings,
            env,
            ticket,
            username,
            password,
            status,
            conclusion,
            failed_job,
            shown,
            release,
            expires_at,
            used,
            use_limit,
            projects,
            truncated,
        } = self;
        // The grant facts belong to `granted` alone, and a basis belongs to `env` alone.
        let release = match (release, expires_at, used, use_limit) {
            (None, None, None, None) => None,
            (Some(Basis::Approved), None, None, None) => Some(Release::Approved),
            (Some(Basis::Granted), Some(expires_at), Some(used), Some(use_limit)) => Some(Release::Granted {
                expires_at,
                used,
                use_limit,
            }),
            _ => return Err(invalid()),
        };
        if release.is_some() != env.is_some() {
            return Err(invalid());
        }
        let alone = code.is_none()
            && bearer.is_none()
            && bindings.is_none()
            && env.is_none()
            && ticket.is_none()
            && username.is_none()
            && password.is_none()
            && status.is_none()
            && conclusion.is_none()
            && failed_job.is_none();
        match (shown, projects, truncated) {
            (None, None, None) => {}
            // `shown` is a marker, so only `true` alone is a result.
            (Some(true), None, None) if alone => return Ok(ResultBody::Shown),
            (None, Some(projects), Some(truncated)) if alone => {
                return Ok(ResultBody::Projects { projects, truncated });
            }
            _ => return Err(invalid()),
        }
        match (
            code, bearer, bindings, env, ticket, username, password, status, conclusion, failed_job,
        ) {
            (None, None, None, None, None, None, None, None, None, None) => Ok(ResultBody::Authenticated),
            (Some(code), None, None, None, None, None, None, None, None, None) => Ok(ResultBody::PairCode { code }),
            (None, Some(bearer), None, None, None, None, None, None, None, None) => Ok(ResultBody::Paired { bearer }),
            (None, None, Some(bindings), None, None, None, None, None, None, None) => {
                Ok(ResultBody::Bindings { bindings: bindings.0 })
            }
            (None, None, None, Some(env), None, None, None, None, None, None) => Ok(ResultBody::Released {
                env: env.0,
                release: release.ok_or_else(invalid)?,
            }),
            (None, None, None, None, Some(ticket), None, None, None, None, None) => Ok(ResultBody::Ticket { ticket }),
            (None, None, None, None, None, Some(username), Some(password), None, None, None) => {
                Ok(ResultBody::Login { username, password })
            }
            (None, None, None, None, None, None, None, Some(status), Some(conclusion), failed_job) => {
                Ok(ResultBody::Workflow {
                    status,
                    conclusion,
                    failed_job,
                })
            }
            _ => Err(invalid()),
        }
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
}

/// Tell a client in another protocol version why its request was refused.
///
/// The envelope repeats the client's own version, because a client discards a reply
/// in any version but its own. The failure envelope has the same fields in every version.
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
        },
    )
}

/// Send one request. On I/O failure discard the connection.
///
/// # Errors
/// Returns an error if the frame exceeds the protocol limit or writing fails.
pub fn write_request(writer: &mut impl Write, request: &Request) -> io::Result<()> {
    write_frame(writer, request)
}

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
    match (reply.ok, reply.result, reply.code) {
        (false, None, Some(code)) => Reply::failure(&reply.id, code),
        (true, Some(result), None) => Reply::success(&reply.id, result.finish()?),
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
