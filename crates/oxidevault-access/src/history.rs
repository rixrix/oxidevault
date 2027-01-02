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
//! | `client_paused`, `client_resumed` | `pair`, `role` |
//! | `bind`, `unbind` | `binding`, `project`, `environment` (omitted for the default), `alias` |
//!
//! No kind has a field for a vault field value, an entry title, a pair label, a pair
//! credential, a pairing code or a program argument. Unknown fields are rejected on read.
//!
//! A [`GrantRecord`] does the same for a timed approval. The grant itself lives only in
//! the desktop's memory. These records say that one was created, used or ended:
//!
//! | Kind | Fields |
//! | --- | --- |
//! | `grant_created` | `grant`, `pair`, `project`, `environment` (omitted for the default), `lifetime_secs`, `use_limit`, `after_lock` |
//! | `grant_used` | `grant`, `use` |
//! | `grant_ended` | `grant`, `reason` |
//!
//! `grant` is an identifier the desktop makes up for its own history. It never appears
//! in a protocol message, and no record holds enough to rebuild a grant: there is no
//! field for a value, an entry title, a program, an argument or a template digest.
// @see docs/specs/300-local-access/spec.md [FR-5] [NFR-1]
// @see docs/specs/300-local-access/design.md [DES-STORE]
// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]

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
    /// The desktop's limiter paused a client. A pause that ends by itself has no record.
    ClientPaused,
    /// The person resumed a paused client, or came back to the desktop.
    ClientResumed,
}

impl AdminKind {
    /// Every kind, in display order.
    pub const ALL: [Self; 8] = [
        Self::Enable,
        Self::Disable,
        Self::Pair,
        Self::Revoke,
        Self::Bind,
        Self::Unbind,
        Self::ClientPaused,
        Self::ClientResumed,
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
            Self::ClientPaused => "client_paused",
            Self::ClientResumed => "client_resumed",
        }
    }

    /// Keys a stored record of this kind may contain, `kind` included.
    pub fn allowed_fields(self) -> &'static [&'static str] {
        match self {
            Self::Enable | Self::Disable => &["kind"],
            Self::Pair | Self::Revoke | Self::ClientPaused | Self::ClientResumed => &["kind", "pair", "role"],
            Self::Bind | Self::Unbind => &["kind", "binding", "project", "environment", "alias"],
        }
    }
}

impl fmt::Display for AdminKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Target of a `pair`, `revoke`, `client_paused` or `client_resumed` record.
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
    ClientPaused(PairTarget),
    ClientResumed(PairTarget),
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
            Self::ClientPaused(_) => AdminKind::ClientPaused,
            Self::ClientResumed(_) => AdminKind::ClientResumed,
        }
    }
}

/// Lifetimes the approval card offers, in seconds: 15 minutes, 30 minutes, 1 hour, 4 hours.
pub const GRANT_LIFETIMES: [u32; 4] = [900, 1_800, 3_600, 14_400];
/// Shortest custom lifetime, in seconds: 5 minutes.
pub const MIN_GRANT_LIFETIME: u32 = 300;
/// Longest custom lifetime, in seconds: 12 hours.
pub const MAX_GRANT_LIFETIME: u32 = 43_200;
/// Most grants held at once for one vault.
pub const MAX_ACTIVE_GRANTS: usize = 8;

/// Whether a grant may last `seconds`: 5 minutes to 12 hours, which covers every fixed
/// option. The desktop checks this itself and does not rely on the approval card.
#[must_use]
pub fn valid_grant_lifetime(seconds: u32) -> bool {
    (MIN_GRANT_LIFETIME..=MAX_GRANT_LIFETIME).contains(&seconds)
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// Uses a grant of `seconds` allows: 100 for each started 15 minutes, so 100 to 4,800.
/// `None` for a lifetime that [`valid_grant_lifetime`] refuses.
#[must_use]
pub fn grant_use_limit(seconds: u32) -> Option<u32> {
    valid_grant_lifetime(seconds).then(|| seconds.div_ceil(900) * 100)
}

/// History kinds for a timed approval.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantKind {
    GrantCreated,
    GrantUsed,
    GrantEnded,
}

impl GrantKind {
    /// Every kind, in the order of a grant's life.
    pub const ALL: [Self; 3] = [Self::GrantCreated, Self::GrantUsed, Self::GrantEnded];

    /// Stable stored name, also usable as the operation name of a history event.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GrantCreated => "grant_created",
            Self::GrantUsed => "grant_used",
            Self::GrantEnded => "grant_ended",
        }
    }

    /// Keys a stored record of this kind may contain, `kind` included.
    pub fn allowed_fields(self) -> &'static [&'static str] {
        match self {
            Self::GrantCreated => &[
                "kind",
                "grant",
                "pair",
                "project",
                "environment",
                "lifetime_secs",
                "use_limit",
                "after_lock",
            ],
            Self::GrantUsed => &["kind", "grant", "use"],
            Self::GrantEnded => &["kind", "grant", "reason"],
        }
    }
}

impl fmt::Display for GrantKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The event that ended a grant. A grant ends at the first one that happens.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantEndReason {
    /// Its lifetime ran out.
    Lifetime,
    /// Its last allowed use was made.
    UseCount,
    /// The person stopped it, on its row or with the lock screen's stop action.
    Stopped,
    /// The vault locked and the grant was not marked to keep working.
    Locked,
    /// Local access was suspended after idle time.
    IdleSuspended,
    /// Local access or the grant's project was paused.
    Paused,
    /// Local access was turned off for the vault.
    TurnedOff,
    /// Another vault was opened.
    VaultSwitched,
    /// The desktop quit.
    Quit,
    /// The grant's pair was revoked.
    PairRevoked,
    /// The grant's project was removed.
    ProjectRemoved,
    /// A binding the grant covers was changed or removed.
    BindingChanged,
    /// The template the grant covers changed.
    TemplateChanged,
    /// The program the grant covers was replaced.
    ProgramChanged,
    /// The record of a use could not be written, so the use was refused.
    HistoryWriteFailed,
    /// The person logged out of the operating system session.
    Logout,
    // @see docs/specs/320-approvals/spec.md [FR-3]
    // @see docs/specs/320-approvals/design.md [DES-GRANT]
    /// An entry the grant covers was moved, recycled, deleted or edited, or its revision
    /// could not be computed.
    EntryChanged,
}

impl GrantEndReason {
    /// Every reason.
    pub const ALL: [Self; 17] = [
        Self::Lifetime,
        Self::UseCount,
        Self::Stopped,
        Self::Locked,
        Self::IdleSuspended,
        Self::Paused,
        Self::TurnedOff,
        Self::VaultSwitched,
        Self::Quit,
        Self::PairRevoked,
        Self::ProjectRemoved,
        Self::BindingChanged,
        Self::TemplateChanged,
        Self::ProgramChanged,
        Self::HistoryWriteFailed,
        Self::Logout,
        Self::EntryChanged,
    ];

    /// Stable stored name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lifetime => "lifetime",
            Self::UseCount => "use_count",
            Self::Stopped => "stopped",
            Self::Locked => "locked",
            Self::IdleSuspended => "idle_suspended",
            Self::Paused => "paused",
            Self::TurnedOff => "turned_off",
            Self::VaultSwitched => "vault_switched",
            Self::Quit => "quit",
            Self::PairRevoked => "pair_revoked",
            Self::ProjectRemoved => "project_removed",
            Self::BindingChanged => "binding_changed",
            Self::TemplateChanged => "template_changed",
            Self::ProgramChanged => "program_changed",
            Self::HistoryWriteFailed => "history_write_failed",
            Self::Logout => "logout",
            Self::EntryChanged => "entry_changed",
        }
    }

    /// Whether a grant marked to keep working after the vault locks outlasts this event.
    /// Only a lock and an idle suspension are outlasted. Every other event ends every
    /// grant it reaches, marked or not.
    #[must_use]
    pub fn spares_held_grant(self) -> bool {
        matches!(self, Self::Locked | Self::IdleSuspended)
    }
}

impl fmt::Display for GrantEndReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a `grant_created` record says about the grant.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GrantCreated {
    /// Identifier the desktop made up for its history. Never sent to a client.
    pub grant: String,
    /// Pair identifier from the store. Never the pair credential or its digest.
    pub pair: String,
    /// Canonical project folder.
    pub project: String,
    /// Absent for the default environment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    /// Chosen lifetime in seconds. See [`valid_grant_lifetime`].
    pub lifetime_secs: u32,
    /// Uses allowed. See [`grant_use_limit`].
    pub use_limit: u32,
    /// The person chose to let the grant keep working after the vault locks.
    pub after_lock: bool,
}

/// One event in the life of a grant, stored as a flat object tagged by `kind`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GrantRecord {
    GrantCreated(GrantCreated),
    /// One release under the grant. The history event names the request.
    GrantUsed {
        grant: String,
        /// Which use this is, counted from 1.
        #[serde(rename = "use")]
        used: u32,
    },
    GrantEnded {
        grant: String,
        reason: GrantEndReason,
    },
}

impl GrantRecord {
    pub fn kind(&self) -> GrantKind {
        match self {
            Self::GrantCreated(_) => GrantKind::GrantCreated,
            Self::GrantUsed { .. } => GrantKind::GrantUsed,
            Self::GrantEnded { .. } => GrantKind::GrantEnded,
        }
    }

    /// The grant this record is about.
    pub fn grant(&self) -> &str {
        match self {
            Self::GrantCreated(created) => &created.grant,
            Self::GrantUsed { grant, .. } | Self::GrantEnded { grant, .. } => grant,
        }
    }
}
