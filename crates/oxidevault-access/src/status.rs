//! The document `status --json` prints, shared by the client that writes it and the
//! tools that read it.
//!
//! The command prints exactly one document in every state it can end in, the failures
//! included: `error` names the state and `next_step` says what the person does next.
//! `tests/fixtures/status.schema.json` freezes the shape and
//! `tests/fixtures/status-documents.json` holds one document for each state.
//!
//! No member holds a field value, an entry title or a credential.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-15] [DES-OUTPUT]

use serde::{Deserialize, Deserializer, Serialize};

use crate::protocol::{BindingState, Code};

/// Whether the desktop answered on its local endpoint.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Desktop {
    Reachable,
    Unreachable,
}

/// Local access for the open vault.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Enabled,
    Disabled,
    Suspended,
    Unknown,
}

/// The vault session.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Vault {
    Unlocked,
    Locked,
    Unknown,
}

/// This client's pair.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pair {
    Paired,
    Unpaired,
    Unknown,
}

/// What is known about one declaration. `Unchecked` when the desktop did not answer for it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AliasState {
    Ready,
    Missing,
    Unchecked,
}

impl From<BindingState> for AliasState {
    fn from(state: BindingState) -> Self {
        match state {
            BindingState::Ready => Self::Ready,
            BindingState::Missing => Self::Missing,
        }
    }
}

/// Every state `status` can end in other than ready. A ready document has no error.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusError {
    /// The folder has no template for the environment.
    NoTemplate,
    /// The template is malformed, sets a reserved key, or the desktop reads it differently.
    InvalidTemplate,
    /// Nothing answered on the local endpoint, or the desktop reported itself unavailable.
    DesktopUnavailable,
    /// The desktop speaks another protocol version.
    UnsupportedVersion,
    Unpaired,
    Disabled,
    Suspended,
    Locked,
    /// The desktop is waiting on an earlier request from this client.
    Busy,
    /// At least one alias is not bound, or the project is not in the open vault.
    MissingBinding,
    /// A local protocol or transport fault, or an answer `status` does not expect.
    TransportError,
}

impl StatusError {
    /// Every state, in the order a request meets them.
    pub const ALL: [Self; 11] = [
        Self::NoTemplate,
        Self::InvalidTemplate,
        Self::DesktopUnavailable,
        Self::UnsupportedVersion,
        Self::Unpaired,
        Self::Disabled,
        Self::Suspended,
        Self::Locked,
        Self::Busy,
        Self::MissingBinding,
        Self::TransportError,
    ];

    /// Stable name, as written in the document.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoTemplate => "no_template",
            Self::InvalidTemplate => "invalid_template",
            Self::DesktopUnavailable => "desktop_unavailable",
            Self::UnsupportedVersion => "unsupported_version",
            Self::Unpaired => "unpaired",
            Self::Disabled => "disabled",
            Self::Suspended => "suspended",
            Self::Locked => "locked",
            Self::Busy => "busy",
            Self::MissingBinding => "missing_binding",
            Self::TransportError => "transport_error",
        }
    }
}

impl From<Code> for StatusError {
    /// The state a desktop answer leaves `status` in. A code that no readiness request
    /// should receive is a fault.
    fn from(code: Code) -> Self {
        match code {
            Code::InvalidTemplate => Self::InvalidTemplate,
            Code::Unavailable => Self::DesktopUnavailable,
            Code::UnsupportedVersion => Self::UnsupportedVersion,
            Code::Unpaired => Self::Unpaired,
            Code::Disabled => Self::Disabled,
            Code::Suspended => Self::Suspended,
            Code::Locked => Self::Locked,
            Code::Busy => Self::Busy,
            Code::MissingBinding => Self::MissingBinding,
            _ => Self::TransportError,
        }
    }
}

// A member that may be `null` but must be written.
fn nullable<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

/// One declaration of the template.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StatusAlias {
    /// The alias a declaration names.
    pub name: String,
    /// The environment key the declaration sets.
    pub key: String,
    pub state: AliasState,
}

/// One environment of the folder, in a `status --all` document.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StatusEnvironment {
    /// `null` for the default environment.
    #[serde(deserialize_with = "nullable")]
    pub environment: Option<String>,
    pub aliases: Vec<StatusAlias>,
    pub ready: bool,
}

/// The whole document. Members are written in this order.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StatusDocument {
    pub desktop: Desktop,
    pub access: Access,
    pub vault: Vault,
    pub pair: Pair,
    /// The project folder the command ran in, as an absolute path.
    pub project: String,
    /// `null` for the default environment, and in a `status --all` document.
    #[serde(deserialize_with = "nullable")]
    pub environment: Option<String>,
    /// Empty in a `status --all` document, which lists them under `environments`.
    pub aliases: Vec<StatusAlias>,
    /// Present only in a `status --all` document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environments: Option<Vec<StatusEnvironment>>,
    /// Every declaration is bound and a `run` would reach the approval step.
    pub ready: bool,
    /// `null` exactly when `ready` is true.
    #[serde(deserialize_with = "nullable")]
    pub error: Option<StatusError>,
    /// One sentence for the person. `null` when there is nothing to do.
    #[serde(deserialize_with = "nullable")]
    pub next_step: Option<String>,
}

impl StatusDocument {
    /// Whether the members agree with each other: `ready` exactly when there is no error,
    /// and only when every declaration is ready and the desktop, local access, the vault
    /// and the pair were all established.
    #[must_use]
    pub fn consistent(&self) -> bool {
        let all_ready = |aliases: &[StatusAlias]| aliases.iter().all(|alias| alias.state == AliasState::Ready);
        let environments = self.environments.as_deref().unwrap_or_default();
        let established = self.desktop == Desktop::Reachable
            && self.access == Access::Enabled
            && self.vault == Vault::Unlocked
            && self.pair == Pair::Paired;
        self.ready == self.error.is_none()
            && environments.iter().all(|each| !each.ready || all_ready(&each.aliases))
            && (self.environments.is_none() || (self.environment.is_none() && self.aliases.is_empty()))
            && (!self.ready || (established && all_ready(&self.aliases) && environments.iter().all(|each| each.ready)))
    }
}
