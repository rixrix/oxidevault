//! Bounded v1 local-broker messages. OS peer checks precede this layer. Pairing,
//! connection state, replay checks and user approval belong to the desktop broker.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;

use serde::ser::SerializeMap as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroizing;

/// Maximum encoded JSON payload, excluding its 4-byte little-endian length.
pub const MAX_FRAME: usize = 64 * 1024;
const VERSION: u8 = 1;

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
    },
    Launch {
        project: String,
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
    fn valid(&self) -> bool {
        match self {
            Self::PairBegin { .. } | Self::Authenticate { .. } => true,
            Self::PairConfirm { code } => valid_code(code),
            Self::CheckBindings { project } => valid_path(project),
            Self::Launch {
                project,
                executable,
                argv,
            } => {
                valid_path(project)
                    && valid_path(executable)
                    && argv.len() <= 128
                    && argv.iter().all(|arg| arg.len() <= 8192 && !arg.contains('\0'))
            }
            Self::LaunchAck { request } | Self::LaunchFailed { request } => valid_id(request),
            Self::WorkflowStatus {
                project,
                binding,
                revision,
            } => {
                valid_path(project)
                    && valid_alias(binding)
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

fn valid_path(text: &str) -> bool {
    Path::new(text).is_absolute() && text.len() <= 4096 && !text.chars().any(char::is_control)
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
    /// Returns an error for invalid ID, comparison code or project path.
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
}

impl fmt::Debug for ResultBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::PairCode { .. } => "PairCode",
            Self::Paired { .. } => "Paired",
            Self::Authenticated => "Authenticated",
            Self::Bindings { .. } => "Bindings",
            Self::Released { .. } => "Released",
            Self::Ticket { .. } => "Ticket",
            Self::Login { .. } => "Login",
            Self::Workflow { .. } => "Workflow",
        })
    }
}

impl ResultBody {
    fn valid(&self) -> bool {
        match self {
            Self::PairCode { code } => valid_code(code),
            Self::Bindings { bindings } => bindings.len() <= 128 && bindings.keys().all(|k| valid_alias(k)),
            Self::Released { env } => {
                env.len() <= 128 && env.iter().all(|(k, v)| valid_alias(k) && !v.expose().contains('\0'))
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
            Self::Login { .. } | Self::Paired { .. } | Self::Authenticated => true,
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
            Self::Released { env } => m.serialize_entry("env", env)?,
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
        } = self;
        match (
            code, bearer, bindings, env, ticket, username, password, status, conclusion, failed_job,
        ) {
            (None, None, None, None, None, None, None, None, None, None) => Ok(ResultBody::Authenticated),
            (Some(code), None, None, None, None, None, None, None, None, None) => Ok(ResultBody::PairCode { code }),
            (None, Some(bearer), None, None, None, None, None, None, None, None) => Ok(ResultBody::Paired { bearer }),
            (None, None, Some(bindings), None, None, None, None, None, None, None) => {
                Ok(ResultBody::Bindings { bindings: bindings.0 })
            }
            (None, None, None, Some(env), None, None, None, None, None, None) => {
                Ok(ResultBody::Released { env: env.0 })
            }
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
                    if result.len() >= 128 || !valid_alias(&key) || result.contains_key(&key) {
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

/// Receive and validate one request. Call after checking the transport peer.
///
/// # Errors
/// Returns a content-free error on invalid JSON, version, framing or parameters.
pub fn read_request(reader: &mut impl Read) -> io::Result<Request> {
    let frame = read_frame(reader)?;
    let request: Request = serde_json::from_slice(&frame).map_err(|_| invalid())?;
    if request.v != VERSION || !valid_id(&request.id) || !request.operation.valid() {
        return Err(invalid());
    }
    Ok(request)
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

fn valid_alias(alias: &str) -> bool {
    let mut bytes = alias.bytes();
    bytes.next().is_some_and(|b| b == b'_' || b.is_ascii_alphabetic())
        && bytes.all(|b| b == b'_' || b.is_ascii_alphanumeric())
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
