//! Readiness facts for `check`, `status` and `setup`.
//!
//! A fact is reported only when a reply established it. A state that hides a later
//! fact leaves that fact `unknown`: a missing socket says nothing about the vault.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-2] [FR-9] [FR-10]

use std::collections::BTreeSet;
use std::env;
use std::io::{self, Write};
use std::thread::sleep;
use std::time::{Duration, Instant};

use oxidevault_access::protocol::{BindingState, Code, Operation, ResultBody};

use crate::client::{self, Client};
use crate::{Failure, Scope, guide, project, read_template};

const UNKNOWN: &str = "unknown";

pub(crate) struct Facts {
    desktop: &'static str,
    access: &'static str,
    vault: &'static str,
    pair: &'static str,
    /// Each alias of the template, in name order, as `ready`, `missing` or `unchecked`.
    pub(crate) aliases: Vec<(String, &'static str)>,
    /// The desktop answered the readiness question for this project.
    pub(crate) answered: bool,
    /// The first state that is not ready, with its next step.
    pub(crate) failure: Option<Failure>,
}

fn missing(aliases: &[&str], scope: &Scope) -> Failure {
    Failure::remote(Code::MissingBinding).with_next(guide::missing(aliases, scope.environment.as_deref()))
}

fn bindings(client: &mut Client, project: &str, scope: &Scope) -> Result<ResultBody, Failure> {
    let (_, body) = client.request(Operation::CheckBindings {
        project: project.to_owned(),
        environment: scope.environment.clone(),
    })?;
    Ok(body)
}

/// Ask the desktop how far a request from this terminal would get. Reads no field value.
///
/// A state a person can change is returned inside the facts. An error is returned only
/// for a fault: a transport or protocol failure, or a template the desktop reads differently.
pub(crate) fn probe(scope: &Scope, aliases: &[&str]) -> Result<Facts, Failure> {
    let project = project()?;
    let mut facts = Facts {
        desktop: "unreachable",
        access: UNKNOWN,
        vault: UNKNOWN,
        pair: UNKNOWN,
        aliases: aliases.iter().map(|alias| ((*alias).to_owned(), "unchecked")).collect(),
        answered: false,
        failure: None,
    };
    let mut client = match Client::connect() {
        Ok(client) => client,
        Err(err) => {
            if !client::has_credential() {
                facts.pair = "unpaired";
            }
            facts.failure = Some(err);
            return Ok(facts);
        }
    };
    facts.desktop = "reachable";
    if let Err(err) = client.authenticate() {
        match err.remote {
            Some(Code::Unpaired) => facts.pair = "unpaired",
            // The desktop answered that its local access store cannot be used.
            Some(Code::Unavailable) => {}
            _ => return Err(err),
        }
        facts.failure = Some(err);
        return Ok(facts);
    }
    facts.pair = "paired";
    match bindings(&mut client, &project, scope) {
        Ok(ResultBody::Bindings { bindings }) => {
            if bindings.keys().map(String::as_str).ne(aliases.iter().copied()) {
                return Err(Failure::remote(Code::PlanChanged));
            }
            (facts.access, facts.vault, facts.answered) = ("enabled", "unlocked", true);
            for ((_, shown), state) in facts.aliases.iter_mut().zip(bindings.values()) {
                *shown = match state {
                    BindingState::Ready => "ready",
                    BindingState::Missing => "missing",
                };
            }
            let absent: Vec<_> = bindings
                .iter()
                .filter(|(_, state)| **state == BindingState::Missing)
                .map(|(alias, _)| alias.as_str())
                .collect();
            if !absent.is_empty() {
                facts.failure = Some(missing(&absent, scope));
            }
        }
        Ok(_) => return Err(Failure::transport()),
        Err(err) => {
            match err.remote {
                // The project, or this environment of it, has no binding yet.
                Some(Code::MissingBinding) => {
                    (facts.access, facts.vault, facts.answered) = ("enabled", "unlocked", true);
                    for (_, shown) in &mut facts.aliases {
                        *shown = "missing";
                    }
                    facts.failure = Some(missing(aliases, scope));
                    return Ok(facts);
                }
                // The desktop reports a suspension or an earlier request before it looks at the vault.
                Some(Code::Locked) => (facts.access, facts.vault) = ("enabled", "locked"),
                Some(Code::Suspended) => facts.access = "suspended",
                Some(Code::Disabled) => facts.access = "disabled",
                Some(Code::Busy) => facts.access = "enabled",
                Some(Code::Unavailable) => {}
                _ => return Err(err),
            }
            facts.failure = Some(err);
        }
    }
    Ok(facts)
}

/// `status`: the facts in a fixed order, as text or as one JSON object.
///
/// The exit status is 0 when everything is ready. Otherwise it is the status `run` would
/// end with in that state: 3 for an unreachable desktop, an unpaired terminal, a locked
/// vault, disabled or suspended access, an earlier request or a missing alias.
pub(crate) fn status(json: bool, scope: &Scope, out: &mut impl Write) -> Result<(), Failure> {
    let template = read_template(scope)?;
    let aliases: Vec<_> = template.aliases().into_iter().collect();
    let facts = probe(scope, &aliases)?;
    let written = if json {
        // Alias and environment names are escaped by the serializer. Every other
        // string is one of this module's constants.
        let quoted = |text: &str| serde_json::Value::from(text).to_string();
        let listed: Vec<_> = facts
            .aliases
            .iter()
            .map(|(alias, state)| format!("{{\"name\":{},\"state\":\"{state}\"}}", quoted(alias)))
            .collect();
        writeln!(
            out,
            "{{\"desktop\":\"{}\",\"access\":\"{}\",\"vault\":\"{}\",\"pair\":\"{}\",\"environment\":{},\"aliases\":[{}],\"ready\":{}}}",
            facts.desktop,
            facts.access,
            facts.vault,
            facts.pair,
            scope.environment.as_deref().map_or_else(|| "null".to_owned(), quoted),
            listed.join(","),
            facts.failure.is_none()
        )
    } else {
        writeln!(
            out,
            "desktop: {}\naccess: {}\nvault: {}\npair: {}",
            facts.desktop, facts.access, facts.vault, facts.pair
        )
        .and_then(|()| {
            // The prefix keeps an alias named like a fact apart from that fact.
            facts
                .aliases
                .iter()
                .try_for_each(|(alias, state)| writeln!(out, "alias {alias}: {state}"))
        })
    };
    written.and_then(|()| out.flush()).map_err(|_| Failure::transport())?;
    facts.failure.map_or(Ok(()), Err)
}

/// Test hooks, not options: `OV_CLI_POLL_MS` replaces the one-second pause between
/// readiness polls, and `OV_CLI_POLL_LIMIT` ends `setup` with the missing-binding
/// status after that many polls. Only a debug build reads them, so a released CLI
/// cannot be sped up or cut short through its environment.
fn tuning(name: &str) -> Option<u64> {
    if !cfg!(debug_assertions) {
        return None;
    }
    env::var(name).ok()?.parse().ok()
}

/// The pause between readiness polls. Never zero, so polling cannot spin.
fn poll_interval(tuned: Option<u64>) -> Duration {
    Duration::from_millis(tuned.unwrap_or(1000).max(1))
}

/// One minute in the queue, one minute visible, plus one readiness poll to learn the outcome.
const PROJECT_WAIT: Duration = Duration::from_secs(121);

/// Polls between two `show_project` requests while the desktop answers `busy`.
const SHOW_RETRY: u64 = 30;

/// Poll ticks in a row that `setup` accepts without an answer from the desktop.
const UNANSWERED_LIMIT: u32 = 5;

/// What one request of the polling loop came to.
enum Answer {
    Body(ResultBody),
    /// The desktop refused, or the request could not be built.
    Refused(Failure),
    /// The connection ended without an answer. The desktop closes every connection when
    /// a binding, a project or a pair changes, so this is expected while aliases are bound.
    Lost,
}

/// A transport failure, as opposed to a refusal the desktop sent.
fn lost(err: &Failure) -> bool {
    err.remote.is_none() && err.status == 5
}

fn ask(link: &mut Option<Client>, op: Operation) -> Answer {
    let Some(client) = link else { return Answer::Lost };
    match client.request(op) {
        Ok((_, body)) => Answer::Body(body),
        Err(err) if lost(&err) => {
            *link = None;
            Answer::Lost
        }
        Err(err) => Answer::Refused(err),
    }
}

fn project_failure(err: Failure, scope: &Scope) -> Failure {
    if matches!(err.remote, Some(Code::Denied | Code::Expired)) {
        err.with_next(guide::not_added(scope.environment.as_deref()))
    } else {
        err
    }
}

/// `setup`: pair when needed, show the project in the desktop and report each alias on
/// stdout once, as it becomes ready. An interrupt ends the process; nothing needs undoing.
///
/// A connection that ends while polling is opened again on the next poll, with the stored
/// credential. An unknown project can be offered once more if its connection closes.
/// Once the desktop reports bindings, polling continues without another folder prompt.
pub(crate) fn setup(scope: &Scope, out: &mut impl Write) -> Result<(), Failure> {
    let template = read_template(scope)?;
    let aliases: Vec<_> = template.aliases().into_iter().collect();
    let project = project()?;
    let client = match Client::authenticated() {
        Err(err) if err.remote == Some(Code::Unpaired) => {
            guide::note(
                "This terminal is not paired. In OxideVault, open Local access and click \"Pair terminal\" \
                 if no pairing window is open.",
            );
            client::pair(&mut io::stderr().lock())?;
            Client::authenticated()?
        }
        other => other?,
    };
    let mut link = Some(client);
    let interval = poll_interval(tuning("OV_CLI_POLL_MS"));
    let limit = tuning("OV_CLI_POLL_LIMIT");
    let (mut shown, mut told_busy, mut polls, mut unanswered) = (false, false, 0u64, 0u32);
    let mut show_from = 0;
    let mut known = false;
    let mut retry_used = false;
    let mut announced = false;
    let started = Instant::now();
    let project_wait = tuning("OV_CLI_PROJECT_WAIT_MS").map_or(PROJECT_WAIT, Duration::from_millis);
    let mut reported = BTreeSet::new();
    loop {
        if !known && started.elapsed() >= project_wait {
            return Err(Failure::remote(Code::MissingBinding).with_next(guide::not_added(scope.environment.as_deref())));
        }
        if link.is_none()
            && let Ok(mut fresh) = Client::connect()
        {
            match fresh.authenticate() {
                Ok(()) => link = Some(fresh),
                Err(err) if lost(&err) => {}
                // The pair was revoked while this command waited, or the store cannot be used.
                Err(err) => return Err(err),
            }
        }
        if !shown && link.is_some() && polls >= show_from {
            let show = Operation::ShowProject {
                project: project.clone(),
                environment: scope.environment.clone(),
            };
            match ask(&mut link, show) {
                Answer::Body(ResultBody::Shown) => {
                    shown = true;
                    if !announced {
                        guide::note(
                            "The project is shown in the Local access screen of OxideVault. Bind each alias there. \
                             Each one is listed here when it is ready. Press Ctrl-C to stop.",
                        );
                        announced = true;
                    }
                }
                Answer::Body(_) => return Err(Failure::transport()),
                // An earlier request is still open. Ask again after a while, not on every
                // poll, so a request the person answers is not offered again at once.
                Answer::Refused(err) if err.remote == Some(Code::Busy) => {
                    show_from = polls + SHOW_RETRY;
                    if !told_busy {
                        guide::note(
                            "OxideVault is busy with an earlier request. Next step: answer it in the desktop. \
                             This command keeps checking.",
                        );
                    }
                    told_busy = true;
                }
                Answer::Refused(err) => return Err(project_failure(err, scope)),
                Answer::Lost => {
                    // An unacknowledged show may already have reached the desktop.
                    if retry_used {
                        return Err(Failure::remote(Code::Unavailable));
                    }
                    retry_used = true;
                }
            }
        }
        let mut waiting: Vec<&str> = aliases.clone();
        let check = Operation::CheckBindings {
            project: project.clone(),
            environment: scope.environment.clone(),
        };
        match ask(&mut link, check) {
            Answer::Body(ResultBody::Bindings { bindings }) => {
                known = true;
                unanswered = 0;
                if bindings.keys().map(String::as_str).ne(aliases.iter().copied()) {
                    return Err(Failure::remote(Code::PlanChanged));
                }
                for alias in &aliases {
                    if bindings.get(*alias) == Some(&BindingState::Ready) && reported.insert(*alias) {
                        writeln!(out, "{alias}: ready")
                            .and_then(|()| out.flush())
                            .map_err(|_| Failure::transport())?;
                    }
                }
                waiting.retain(|alias| bindings.get(*alias) != Some(&BindingState::Ready));
                if waiting.is_empty() {
                    break;
                }
            }
            Answer::Body(_) => return Err(Failure::transport()),
            // The desktop does not know the project. An added project answers with a body.
            Answer::Refused(err) if err.remote == Some(Code::MissingBinding) => {
                unanswered = 0;
                if known {
                    return Err(err.with_next(guide::not_added(scope.environment.as_deref())));
                }
            }
            // The desktop is showing a request: keep waiting.
            Answer::Refused(err) if err.remote == Some(Code::Busy) => unanswered = 0,
            Answer::Refused(err) => return Err(project_failure(err, scope)),
            Answer::Lost => {
                if shown && !known && !retry_used {
                    // The old connection owned that folder confirmation. Reauthenticate and
                    // re-offer it once within the original deadline. A denial ends the loop.
                    retry_used = true;
                    shown = false;
                }
                unanswered += 1;
                // The desktop quit, or local access was turned off or suspended for good.
                if unanswered >= UNANSWERED_LIMIT {
                    return Err(Failure::remote(Code::Unavailable));
                }
            }
        }
        polls += 1;
        if limit.is_some_and(|limit| polls >= limit) {
            return Err(missing(&waiting, scope));
        }
        sleep(interval);
    }
    guide::note("Every alias is ready. Try:");
    let environment = scope
        .environment
        .as_ref()
        .map_or_else(String::new, |name| format!("--env {name} "));
    writeln!(out, "oxidevault-cli run {environment}-- /bin/pwd").map_err(|_| Failure::transport())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_poll_interval_is_never_zero() {
        assert_eq!(poll_interval(None), Duration::from_secs(1));
        assert_eq!(poll_interval(Some(0)), Duration::from_millis(1));
        assert_eq!(poll_interval(Some(25)), Duration::from_millis(25));
    }
}
