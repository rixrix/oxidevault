//! Git credentials: which host an entry answers for, and the release of one login.
//!
//! A host belongs to one vault and to no project. The requester names the host and may name a
//! repository path. The desktop can check neither, nor which Git operation runs, so every
//! request asks, the card says who receives the value, and no timed approval exists for it.
//!
//! The path stays in memory with the waiting request. It is never stored and never logged.
// @see docs/specs/320-approvals/spec.md [FR-6]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
// @see docs/specs/420-git-helper/spec.md [FR-3]
// @see docs/specs/420-git-helper/design.md [DES-REPLY]

use std::time::Instant;

use oxidevault_access::protocol::{Code, Operation, PairingUse, Request, ResultBody, Secret};
use oxidevault_core::{AccessFieldError, EntryId, VaultService};

use super::store::GitHost;
use super::{Action, AliasState, DesktopAccess, bounded, clock, describe, entry_state, random_id, vault};
use crate::session::Session;

/// A waiting Git credential request. It has no `Debug`, because the path is the requester's.
pub(super) struct Plan {
    /// The host as the requester wrote it.
    pub host: String,
    /// The repository path, only when the requester sent one.
    pub path: Option<String>,
    /// The binding as it was when the request arrived. The release compares it again.
    pub binding: GitHost,
    /// Entry title at the time of the request.
    pub title: String,
}

/// What the card of a Git credential request shows. It holds no field value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GitSummary {
    /// From the requester, unchecked.
    pub host: String,
    /// From the requester, unchecked, and only when it sent one.
    pub path: Option<String>,
    pub entry: String,
    pub field: String,
    /// The pair that asked: label, role and short identifier.
    pub recipient: String,
    /// Who works through the pairing that asks. `None`: the person has not said.
    pub pairing_use: Option<PairingUse>,
}

/// One Git host of the open vault as the screen lists it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GitHostRow {
    /// Identifier for [`DesktopAccess::remove_git_host`].
    pub id: String,
    pub entry: Option<EntryId>,
    pub host: String,
    pub field: String,
    /// Title of the entry. `None` while the entry is missing, recycled or expired.
    pub title: Option<String>,
    pub state: AliasState,
}

/// Whether the shared protocol accepts these as a request, so the desktop has no second set
/// of rules for a host or a path.
fn valid(host: &str, path: Option<&str>) -> bool {
    let operation = Operation::GitCredential {
        host: host.to_owned(),
        path: path.map(str::to_owned),
    };
    Request::new("git", operation).is_ok()
}

/// The host in the form a binding stores: lower case, with its port only when one was named.
/// `None` for anything that is not a plain host, and for a port with a leading zero, which
/// would be a second spelling of the same port.
pub(super) fn canonical_host(text: &str) -> Option<String> {
    let port = text.rsplit_once(':').filter(|(_, port)| !port.contains(']'));
    if port.is_some_and(|(_, port)| port.starts_with('0')) || !valid(text, None) {
        return None;
    }
    Some(text.to_ascii_lowercase())
}

/// Whether a field may be given to Git as the password. The user name goes in its own field
/// and an address is no credential.
pub(super) fn password_field(name: &str) -> bool {
    !matches!(name, "UserName" | "URL")
}

/// A value Git's line format can carry: one line with no control character.
fn safe(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

/// Read the login and check that Git can carry it. Git reads one `key=value` line for each
/// field, so a line break inside a value could add a field that the entry does not hold.
/// An entry without a user name gives the password alone.
fn login(svc: &VaultService, entry: EntryId, field: &str) -> Result<ResultBody, Code> {
    let username = match svc.read_access_field(entry, "UserName", clock()) {
        Ok(name) => Some(name).filter(|name| !name.as_str().is_empty()),
        Err(AccessFieldError::FieldMissing) => None,
        Err(_) => return Err(Code::BindingChanged),
    };
    let password = svc
        .read_access_field(entry, field, clock())
        .map_err(|_| Code::BindingChanged)?;
    if !safe(password.as_str()) || username.as_ref().is_some_and(|name| !safe(name.as_str())) {
        return Err(Code::Unavailable);
    }
    Ok(ResultBody::Credential {
        username: username.map(|name| Secret::new(name.as_str().into())),
        password: Secret::new(password.as_str().into()),
    })
}

/// Why an allowed Git request released nothing, for the person who allowed it. It names no
/// host, path or value.
pub(super) fn failure_text(code: Code) -> String {
    let why = match code {
        Code::Cancelled => "The request, the vault or local access changed while the card was shown.",
        Code::MissingBinding | Code::BindingChanged => {
            "The Git host, its entry or its field changed or is no longer available."
        }
        Code::Unpaired | Code::WrongCapability => "This client may no longer ask for a Git credential.",
        Code::ResultTooLarge => "The entry's user name or password is too long to send.",
        Code::Unavailable => {
            "The entry's password is empty, its user name or password holds a line break or another \
             control character, or the history could not be written."
        }
        _ => "The request could not be answered.",
    };
    format!("Nothing was released. {why}")
}

fn entry_id(binding: &GitHost) -> Result<EntryId, Code> {
    binding
        .entry
        .parse()
        .map(EntryId::from_uuid)
        .map_err(|_| Code::BindingChanged)
}

fn host_state(svc: &VaultService, binding: &GitHost) -> AliasState {
    entry_state(svc, entry_id(binding).ok(), &binding.field)
}

impl DesktopAccess {
    /// Let `field` of `entry` answer Git for `host`, in the open vault only.
    ///
    /// # Errors
    /// The host is not a plain host, already has a credential in this vault, or the entry's
    /// login cannot be given to Git, or the store cannot be written. Then nothing changed.
    pub(crate) fn bind_git_host(&mut self, s: &Session, host: &str, entry: EntryId, field: &str) -> Result<(), String> {
        let (svc, vault_path, vault_root) = describe(vault(s))?;
        if self
            .vault_scope
            .as_ref()
            .is_none_or(|(path, root)| *path != vault_path || *root != vault_root)
        {
            return Err("Local access is off.".into());
        }
        let host = canonical_host(host).ok_or(
            "Enter the host as Git names it, for example git.example.com or git.example.com:8443, \
             without https:// or a path.",
        )?;
        let store = describe(self.storage())?;
        if store.git_host_taken(&vault_path, &vault_root, &host) {
            return Err("This host already has a credential. Remove it first.".into());
        }
        if !password_field(field) || svc.check_access_field(entry, field, clock()).is_err() {
            return Err("Choose an available entry field that holds a password.".into());
        }
        // Said now, while the person can act on it. The release checks the values again.
        login(svc, entry, field).map_err(|_| {
            "Git cannot use this entry. Its password must not be empty, and its user name and password \
             must hold no line break or other control character."
        })?;
        store
            .bind_git_host(GitHost {
                id: random_id(),
                vault_path,
                vault_root,
                host,
                entry: entry.uuid().to_string(),
                field: field.into(),
            })
            .map_err(|_| "Could not save the Git host.".to_owned())
    }

    /// Remove one Git host of the open vault. A request that waits for it is cancelled.
    ///
    /// # Errors
    /// The identifier is not a Git host of this vault, or the store cannot be written.
    pub(crate) fn remove_git_host(&mut self, id: &str, now: Instant) -> Result<(), String> {
        let known = match (&self.store, &self.vault_scope) {
            (Some(store), Some((path, root))) => store
                .state
                .git_hosts
                .iter()
                .any(|b| b.id == id && b.vault_path == *path && b.vault_root == *root),
            _ => return Err("Local access is off.".into()),
        };
        if !known {
            return Err("This Git host is no longer available.".into());
        }
        describe(self.storage())?
            .remove_git_host(id)
            .map_err(|_| "Could not remove the Git host.")?;
        self.cancel_waiting(
            Code::Cancelled,
            now,
            |plan| matches!(&plan.action, Action::GitCredential(git) if git.binding.id == id),
        );
        Ok(())
    }

    /// The Git hosts of the open vault, by host. Titles and states only.
    pub(crate) fn git_hosts(&self, s: &Session) -> Vec<GitHostRow> {
        let (Some(store), Ok((svc, path, root))) = (&self.store, vault(s)) else {
            return vec![];
        };
        let bindings: Vec<_> = store
            .state
            .git_hosts
            .iter()
            .filter(|b| b.vault_path == path && b.vault_root == root)
            .collect();
        if bindings.is_empty() {
            return vec![];
        }
        let candidates = svc.access_candidates(clock());
        let mut rows: Vec<_> = bindings
            .into_iter()
            .map(|b| GitHostRow {
                id: b.id.clone(),
                entry: entry_id(b).ok(),
                host: b.host.clone(),
                field: b.field.clone(),
                title: entry_id(b)
                    .ok()
                    .and_then(|entry| candidates.iter().find(|c| c.id == entry))
                    .map(|c| c.title.clone()),
                state: host_state(svc, b),
            })
            .collect();
        rows.sort_by(|a, b| a.host.cmp(&b.host));
        rows
    }

    // @see docs/specs/320-approvals/spec.md [FR-6]
    // @see docs/specs/320-approvals/design.md [DES-SCOPE]
    /// Whether this pair may ask for a Git credential at all. An agent's pairing may not, and
    /// it is told so before any host is looked up. Only an explicit person pairing is eligible.
    pub(super) fn may_ask_git(&self, pair: &str) -> Result<(), Code> {
        if !self.is_terminal(pair) {
            return Err(Code::Unpaired);
        }
        match self.pairing_use(pair) {
            Some(PairingUse::Person) => Ok(()),
            Some(PairingUse::Agent) | None => Err(Code::WrongCapability),
        }
    }

    /// The one binding of the open vault for exactly this host and port, with a usable entry.
    fn git_binding(&self, s: &Session, host: &str) -> Result<GitHost, Code> {
        let (svc, path, root) = vault(s)?;
        let host = host.to_ascii_lowercase();
        let store = self.store.as_ref().ok_or(Code::Disabled)?;
        let mut found = store
            .state
            .git_hosts
            .iter()
            .filter(|b| b.vault_path == path && b.vault_root == root && b.host == host);
        // Two bindings for one host cannot be stored. If a journal holds them, neither answers.
        let (Some(binding), None) = (found.next(), found.next()) else {
            return Err(Code::MissingBinding);
        };
        if !password_field(&binding.field) || host_state(svc, binding) != AliasState::Ready {
            return Err(Code::MissingBinding);
        }
        Ok(binding.clone())
    }

    // @see docs/specs/320-approvals/spec.md [FR-6]
    // @see docs/specs/320-approvals/design.md [DES-SCOPE]
    /// Prepare the card for a request. No field value is read.
    pub(super) fn plan_git(&self, s: &Session, host: String, path: Option<String>) -> Result<Plan, Code> {
        // The frame reader checked both. Check again where they are shown.
        if !valid(&host, path.as_deref()) {
            return Err(Code::InvalidRequest);
        }
        let binding = self.git_binding(s, &host)?;
        let entry = entry_id(&binding)?;
        let (svc, _, _) = vault(s)?;
        let title = svc
            .access_candidates(clock())
            .into_iter()
            .find(|c| c.id == entry)
            .map(|c| c.title)
            .ok_or(Code::MissingBinding)?;
        Ok(Plan {
            host,
            path,
            binding,
            title,
        })
    }

    // @see docs/specs/320-approvals/spec.md [FR-6]
    // @see docs/specs/320-approvals/design.md [DES-SCOPE]
    /// Check everything the card stated once more, then read the login for this one answer.
    pub(super) fn release_git(&self, s: &Session, request: &str, pair: &str, plan: &Plan) -> Result<ResultBody, Code> {
        self.may_ask_git(pair)?;
        if self.git_binding(s, &plan.host)? != plan.binding {
            return Err(Code::BindingChanged);
        }
        let (svc, _, _) = vault(s)?;
        bounded(request, login(svc, entry_id(&plan.binding)?, &plan.binding.field)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_is_lowered_and_keeps_only_a_port_that_was_named() {
        for (text, stored) in [
            ("Git.Example.COM", "git.example.com"),
            ("git.example.com:443", "git.example.com:443"),
            ("localhost", "localhost"),
            ("[2001:DB8::1]", "[2001:db8::1]"),
            ("[2001:db8::0]", "[2001:db8::0]"),
            ("[2001:db8::1]:8443", "[2001:db8::1]:8443"),
        ] {
            assert_eq!(canonical_host(text).as_deref(), Some(stored), "{text}");
        }
        for text in [
            "",
            "https://git.example.com",
            "git.example.com/path",
            "user@git.example.com",
            "*.example.com",
            "git.example.com:",
            "git.example.com:0",
            "git.example.com:0443",
            "[2001:db8::1]:0443",
            "git.example.com:65536",
            " git.example.com",
            "git.example.com\r\n",
            "git.example.com\0",
        ] {
            assert_eq!(canonical_host(text), None, "{text:?}");
        }
    }

    #[test]
    fn only_one_line_without_control_characters_is_safe() {
        assert!(safe("synthetic value = with spaces"));
        for text in ["", "a\nb", "a\rb", "a\0b", "a\tb", "a\u{7f}b", "a\u{85}b"] {
            assert!(!safe(text), "{text:?}");
        }
    }

    #[test]
    fn every_failure_says_that_nothing_was_released() {
        for code in [
            Code::Cancelled,
            Code::MissingBinding,
            Code::WrongCapability,
            Code::ResultTooLarge,
            Code::Unavailable,
            Code::Denied,
        ] {
            assert!(failure_text(code).starts_with("Nothing was released. "), "{code:?}");
        }
    }
}
