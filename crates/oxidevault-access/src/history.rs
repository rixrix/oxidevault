//! History shape for administrative actions on local access.
//!
//! The desktop's history event supplies the vault identifier, event ID, time and
//! outcome. An [`AdminRecord`] adds what the action targeted, as opaque identifiers
//! and names the user already chose:
//!
//! | Kind | Fields |
//! | --- | --- |
//! | `enable`, `disable` | none |
//! | `pair`, `revoke` | `pair`, `role` |
//! | `bind`, `unbind` | `binding`, `project`, `environment` (omitted for the default), `alias` |
//!
//! No kind has a field for a vault field value, an entry title, a pair label, a pair
//! credential, a pairing code or a program argument. Unknown fields are rejected on read.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::protocol::Role;

/// Administrative actions that history records beside requests.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AdminKind {
    Enable,
    Disable,
    Pair,
    Revoke,
    Bind,
    Unbind,
}

impl AdminKind {
    /// Every kind, in display order.
    pub const ALL: [Self; 6] = [
        Self::Enable,
        Self::Disable,
        Self::Pair,
        Self::Revoke,
        Self::Bind,
        Self::Unbind,
    ];

    /// Stable stored name, also usable as the operation name of a history event.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enable => "enable",
            Self::Disable => "disable",
            Self::Pair => "pair",
            Self::Revoke => "revoke",
            Self::Bind => "bind",
            Self::Unbind => "unbind",
        }
    }

    /// Keys a stored record of this kind may contain, `kind` included.
    pub fn allowed_fields(self) -> &'static [&'static str] {
        match self {
            Self::Enable | Self::Disable => &["kind"],
            Self::Pair | Self::Revoke => &["kind", "pair", "role"],
            Self::Bind | Self::Unbind => &["kind", "binding", "project", "environment", "alias"],
        }
    }
}

impl fmt::Display for AdminKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Target of a `pair` or `revoke` record.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PairTarget {
    /// Pair identifier from the store. Never the pair credential or its digest.
    pub pair: String,
    pub role: Role,
}

/// Target of a `bind` or `unbind` record.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BindingTarget {
    /// Binding identifier from the store.
    pub binding: String,
    /// Canonical project folder, as stored in the binding.
    pub project: String,
    /// Absent for the default environment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    pub alias: String,
}

/// One administrative action, stored as a flat object tagged by `kind`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AdminRecord {
    // Braces, because a unit variant would ignore unknown fields on read.
    Enable {},
    Disable {},
    Pair(PairTarget),
    /// Revoking a pair. Removing a binding is `unbind`.
    Revoke(PairTarget),
    Bind(BindingTarget),
    Unbind(BindingTarget),
}

impl AdminRecord {
    pub fn kind(&self) -> AdminKind {
        match self {
            Self::Enable {} => AdminKind::Enable,
            Self::Disable {} => AdminKind::Disable,
            Self::Pair(_) => AdminKind::Pair,
            Self::Revoke(_) => AdminKind::Revoke,
            Self::Bind(_) => AdminKind::Bind,
            Self::Unbind(_) => AdminKind::Unbind,
        }
    }
}
