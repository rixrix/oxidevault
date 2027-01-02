//! Readiness facts for `check`, `status` and `setup`, and the `projects` listing.
//!
//! A fact is reported only when a reply established it. A state that hides a later
//! fact leaves that fact `unknown`: a missing socket says nothing about the vault.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-2] [FR-3] [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-PAIR] [DES-READ]

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::thread::sleep;
use std::time::{Duration, Instant};

use oxidevault_access::protocol::{BindingState, Code, Operation, ResultBody};
use oxidevault_access::status::{
    Access, AliasState, Desktop, Pair, StatusAlias, StatusDocument, StatusEnvironment, StatusError, Vault,
};
use oxidevault_access::template;

use crate::client::{self, Client};
use crate::guide::Guidance;
use crate::render::{self, SetupTable, Style};
use crate::{Declaration, Failure, Scope, declarations, guide, project, read_template, unchecked};

/// What one probe of the desktop established. A fact stays unknown until a reply says it.
pub(crate) struct Facts {
    desktop: Desktop,
    access: Access,
    vault: Vault,
    pair: Pair,
    /// Each declaration of the template, in key order.
    pub(crate) aliases: Vec<StatusAlias>,
    /// The desktop answered the readiness question for this project.
    pub(crate) answered: bool,
    /// The first state that is not ready, with its next step.
    pub(crate) failure: Option<Failure>,
    /// The failure is a fault, not a state a person can change.
    pub(crate) fault: bool,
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

/// The alias names of a template, each once, in name order.
fn names(declarations: &[Declaration]) -> Vec<&str> {
    declarations
        .iter()
        .map(|declaration| declaration.alias.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Ask the desktop how far a request from this terminal would get. Reads no field value.
///
/// A state a person can change is a failure inside the facts. A fault, such as a transport
/// or protocol failure or a template the desktop reads differently, is one too, with
/// `fault` set.
pub(crate) fn probe(scope: &Scope, declarations: &[Declaration]) -> Facts {
    let mut facts = Facts {
        desktop: Desktop::Unreachable,
        access: Access::Unknown,
        vault: Vault::Unknown,
        pair: Pair::Unknown,
        aliases: unchecked(declarations),
        answered: false,
        failure: None,
        fault: false,
    };
    if let Err(err) = ask_desktop(&mut facts, scope, declarations) {
        facts.fault = true;
        facts.failure = Some(err);
    }
    facts
}

/// Fill `facts` as far as the desktop answers. An `Err` is a fault.
fn ask_desktop(facts: &mut Facts, scope: &Scope, declarations: &[Declaration]) -> Result<(), Failure> {
    let project = project()?;
    let aliases = names(declarations);
    let mut client = match Client::connect() {
        Ok(client) => client,
        Err(err) => {
            if !client::has_credential() {
                facts.pair = Pair::Unpaired;
            }
            facts.failure = Some(err);
            return Ok(());
        }
    };
    facts.desktop = Desktop::Reachable;
    if let Err(err) = client.authenticate() {
        match err.remote {
            Some(Code::Unpaired) => facts.pair = Pair::Unpaired,
            // The desktop answered that its local access store cannot be used.
            Some(Code::Unavailable) => {}
            _ => return Err(err),
        }
        facts.failure = Some(err);
        return Ok(());
    }
    facts.pair = Pair::Paired;
    match bindings(&mut client, &project, scope) {
        Ok(ResultBody::Bindings { bindings }) => {
            if bindings.keys().map(String::as_str).ne(aliases.iter().copied()) {
                return Err(Failure::remote(Code::PlanChanged));
            }
            (facts.access, facts.vault, facts.answered) = (Access::Enabled, Vault::Unlocked, true);
            for alias in &mut facts.aliases {
                alias.state = bindings
                    .get(&alias.name)
                    .map_or(AliasState::Unchecked, |state| (*state).into());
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
                    (facts.access, facts.vault, facts.answered) = (Access::Enabled, Vault::Unlocked, true);
                    for alias in &mut facts.aliases {
                        alias.state = AliasState::Missing;
                    }
                    facts.failure = Some(missing(&aliases, scope));
                    return Ok(());
                }
                // The desktop reports a suspension or an earlier request before it looks at the vault.
                Some(Code::Locked) => (facts.access, facts.vault) = (Access::Enabled, Vault::Locked),
                Some(Code::Suspended) => facts.access = Access::Suspended,
                Some(Code::Disabled) => facts.access = Access::Disabled,
                Some(Code::Busy) => facts.access = Access::Enabled,
                Some(Code::Unavailable) => {}
                _ => return Err(err),
            }
            facts.failure = Some(err);
        }
    }
    Ok(())
}

fn error_state(failure: &Failure) -> StatusError {
    failure.state.unwrap_or(StatusError::TransportError)
}

fn next_step(failure: Option<&Failure>) -> Option<String> {
    failure
        .and_then(|failure| failure.next.as_ref())
        .map(Guidance::sentence)
}

/// The document `status --json` prints for one environment.
fn document(project: &str, scope: &Scope, facts: &Facts) -> StatusDocument {
    StatusDocument {
        desktop: facts.desktop,
        access: facts.access,
        vault: facts.vault,
        pair: facts.pair,
        project: project.to_owned(),
        environment: scope.environment.clone(),
        aliases: facts.aliases.clone(),
        environments: None,
        ready: facts.failure.is_none(),
        error: facts.failure.as_ref().map(error_state),
        next_step: next_step(facts.failure.as_ref()),
    }
}

/// The document for a template that could not be read: nothing was asked of the desktop.
fn unread(project: &str, scope: Option<&Scope>, failure: &Failure) -> StatusDocument {
    StatusDocument {
        desktop: Desktop::Unreachable,
        access: Access::Unknown,
        vault: Vault::Unknown,
        pair: Pair::Unknown,
        project: project.to_owned(),
        environment: scope.and_then(|scope| scope.environment.clone()),
        aliases: Vec::new(),
        environments: None,
        ready: false,
        error: Some(error_state(failure)),
        next_step: next_step(Some(failure)),
    }
}

pub(crate) fn home() -> Option<String> {
    env::var("HOME").ok()
}

fn write_out(out: &mut impl Write, text: &str) -> Result<(), Failure> {
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|_| Failure::transport())
}

/// Print the document of an unreadable template when `--json` asked for one, then fail as
/// every other command does: the message and the next step go to stderr.
fn template_failure(
    json: bool,
    project: &str,
    scope: Option<&Scope>,
    failure: Failure,
    out: &mut impl Write,
) -> Result<(), Failure> {
    if json {
        write_out(
            out,
            &render::status_json(&unread(project, scope, &failure), Style::detect().pretty),
        )?;
    }
    Err(failure)
}

/// What a document names as its project when the working directory cannot be resolved.
const UNKNOWN_PROJECT: &str = "unavailable";

/// `status --json` stopped before it read anything, for a reason of the command line or
/// the environment. It prints the document of that state, then fails as usual.
pub(crate) fn refused(scope: Option<&Scope>, failure: Failure, out: &mut impl Write) -> Result<(), Failure> {
    let project = project().unwrap_or_else(|_| UNKNOWN_PROJECT.to_owned());
    template_failure(true, &project, scope, failure, out)
}

/// The environments a folder declares: the default template and each named one.
fn discover() -> Vec<Scope> {
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(".").into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name == template::FILE_NAME {
            found.insert(None);
        } else if let Some(environment) = name
            .strip_prefix(template::FILE_NAME)
            .and_then(|rest| rest.strip_prefix('.'))
            .filter(|environment| template::valid_environment(environment))
        {
            found.insert(Some(environment.to_owned()));
        }
    }
    found
        .into_iter()
        .filter_map(|environment| {
            let file = template::file_name(environment.as_deref())?;
            Some(Scope { environment, file })
        })
        .collect()
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
/// `status`: the facts in a fixed order, as sections or as one JSON document.
///
/// The exit status is 0 when everything is ready. Otherwise it is the status `run` would
/// end with in that state: 3 for an unreachable desktop, an unpaired terminal, a locked
/// vault, disabled or suspended access, an earlier request or a missing alias. With
/// `--json` stdout holds one document in each of those states, and in the states of an
/// unreadable template (status 2) and a fault (status 5).
pub(crate) fn status(json: bool, all: bool, scope: &Scope, out: &mut impl Write) -> Result<(), Failure> {
    let project = match project() {
        Ok(project) => project,
        Err(failure) => return template_failure(json, UNKNOWN_PROJECT, (!all).then_some(scope), failure, out),
    };
    if all {
        return status_all(json, &project, out);
    }
    let template = match read_template(scope) {
        Ok(template) => template,
        Err(failure) => return template_failure(json, &project, Some(scope), failure, out),
    };
    let declarations = declarations(&template);
    let facts = probe(scope, &declarations);
    let document = document(&project, scope, &facts);
    debug_assert!(document.consistent());
    let style = Style::detect();
    let text = if json {
        render::status_json(&document, style.pretty)
    } else {
        render::status_text(&document, client::current_label(), home().as_deref(), style.color)
    };
    write_out(out, &text)?;
    facts.failure.map_or(Ok(()), Err)
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
/// `status --all`: every environment of the folder in one document.
fn status_all(json: bool, project: &str, out: &mut impl Write) -> Result<(), Failure> {
    let scopes = discover();
    if scopes.is_empty() {
        let default = Scope {
            environment: None,
            file: template::FILE_NAME.to_owned(),
        };
        let failure = read_template(&default).err().unwrap_or_else(Failure::transport);
        return template_failure(json, project, None, failure, out);
    }
    let mut declared = Vec::new();
    for scope in &scopes {
        match read_template(scope) {
            Ok(template) => declared.push(declarations(&template)),
            Err(failure) => return template_failure(json, project, None, failure, out),
        }
    }
    // Without an answer for the first environment the others are not asked either.
    let mut asked = vec![probe(&scopes[0], &declared[0])];
    for (scope, declarations) in scopes.iter().zip(&declared).skip(1) {
        asked.push(if asked[0].answered {
            probe(scope, declarations)
        } else {
            Facts {
                aliases: unchecked(declarations),
                failure: None,
                answered: false,
                fault: false,
                ..skeleton(&asked[0])
            }
        });
    }
    let environments: Vec<StatusEnvironment> = scopes
        .iter()
        .zip(&asked)
        .map(|(scope, facts)| StatusEnvironment {
            environment: scope.environment.clone(),
            aliases: facts.aliases.clone(),
            ready: facts.answered && facts.failure.is_none(),
        })
        .collect();
    let (desktop, access, vault, pair) = (asked[0].desktop, asked[0].access, asked[0].vault, asked[0].pair);
    let failure = asked.into_iter().find_map(|facts| facts.failure);
    let document = StatusDocument {
        desktop,
        access,
        vault,
        pair,
        project: project.to_owned(),
        environment: None,
        aliases: Vec::new(),
        ready: failure.is_none(),
        error: failure.as_ref().map(error_state),
        next_step: next_step(failure.as_ref()),
        environments: Some(environments),
    };
    debug_assert!(document.consistent());
    let style = Style::detect();
    let text = if json {
        render::status_json(&document, style.pretty)
    } else {
        render::all_text(&document, client::current_label(), home().as_deref(), style.color)
    };
    write_out(out, &text)?;
    failure.map_or(Ok(()), Err)
}

/// The connection facts of `first`, for environments that were not asked.
fn skeleton(first: &Facts) -> Facts {
    Facts {
        desktop: first.desktop,
        access: first.access,
        vault: first.vault,
        pair: first.pair,
        aliases: Vec::new(),
        answered: false,
        failure: None,
        fault: false,
    }
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
/// `projects`: the projects and environments bound in the open vault. Names and states only.
pub(crate) fn projects(json: bool, out: &mut impl Write) -> Result<(), Failure> {
    let style = Style::detect();
    let listed = Client::authenticated().and_then(|mut client| client.request(Operation::ListProjects {}));
    let (rows, truncated) = match listed {
        Ok((_, ResultBody::Projects { projects, truncated })) => (projects, truncated),
        Ok(_) => return projects_failure(json, style, Failure::transport(), out),
        Err(failure) => return projects_failure(json, style, failure, out),
    };
    if json {
        let value = serde_json::json!({"projects": rows, "truncated": truncated});
        write_out(out, &render::value_json(&value, style.pretty))?;
    } else {
        write_out(out, &render::projects_text(&rows, home().as_deref(), style.color))?;
    }
    if rows.is_empty() {
        guide::show(&Guidance::new(
            "run `oxidevault-cli setup` in a project folder to add it.",
        ));
    }
    if truncated {
        guide::note("Hint: the answer was cut short, so later projects are not shown.");
    }
    Ok(())
}

/// A refused listing. With `--json` stdout still holds one document: the list shape with
/// no rows, the state as `error` and the next step.
fn projects_failure(json: bool, style: Style, failure: Failure, out: &mut impl Write) -> Result<(), Failure> {
    if json {
        let mut value = serde_json::json!({
            "projects": [],
            "truncated": false,
            "error": error_state(&failure).as_str(),
            "next_step": next_step(Some(&failure)),
        });
        // A refusal that states a wait adds its code and the seconds. No other member changes.
        // @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
        // @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
        if let (Some(code), Some(seconds)) = (failure.remote, failure.retry_after_s) {
            value["code"] = serde_json::json!(code);
            value["retry_after_s"] = seconds.into();
        }
        write_out(out, &render::value_json(&value, style.pretty))?;
    }
    Err(failure)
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

// @see docs/specs/400-cli-and-terminal/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-PAIR]
/// `setup`: pair when needed, show the project in the desktop and report each alias on
/// stdout once, as it becomes ready. An interrupt ends the process; nothing needs undoing.
///
/// A connection that ends while polling is opened again on the next poll, with the stored
/// credential. An unknown project can be offered once more if its connection closes.
/// Once the desktop reports bindings, polling continues without another folder prompt.
pub(crate) fn setup(scope: &Scope, out: &mut impl Write) -> Result<(), Failure> {
    let template = read_template(scope)?;
    let declared = declarations(&template);
    let aliases = names(&declared);
    let project = project()?;
    let style = Style::detect();
    let table = SetupTable::new(
        &declared
            .iter()
            .map(|declaration| (declaration.alias.clone(), declaration.key.clone()))
            .collect::<Vec<_>>(),
        style.color,
    );
    let mut printed_top = false;
    let client = match Client::authenticated() {
        Err(err) if err.remote == Some(Code::Unpaired) => {
            guide::note(
                "This terminal is not paired.\nIn OxideVault, open Local access and click \"Pair terminal\" if no \
                 pairing\nwindow is open.",
            );
            client::pair(false, &mut io::stderr().lock())?;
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
                            "The project is shown in the Local access screen of OxideVault.\nBind each alias there. Each \
                             one is listed here when it is ready.\nPress Ctrl-C to stop.",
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
                            "OxideVault is busy with an earlier request.\nNext: answer it in the desktop. \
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
                        // The sections above the first row are printed with it, so a setup
                        // that ends before any alias is ready leaves stdout empty.
                        let mut text = String::new();
                        if !printed_top {
                            text.push_str(&table.top(
                                client::current_label(),
                                &project,
                                scope.environment.as_deref(),
                                env::var("HOME").ok().as_deref(),
                                declared.len(),
                            ));
                            printed_top = true;
                        }
                        for declaration in declared.iter().filter(|declaration| declaration.alias == *alias) {
                            text.push_str(&table.ready_row(&declaration.alias, &declaration.key));
                        }
                        write_out(out, &text)?;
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
    guide::note("Every alias is ready.");
    let environment = scope
        .environment
        .as_ref()
        .map_or_else(String::new, |name| format!("--env {name} "));
    let mut text = String::new();
    if !printed_top {
        text.push_str(&table.top(
            client::current_label(),
            &project,
            scope.environment.as_deref(),
            env::var("HOME").ok().as_deref(),
            declared.len(),
        ));
    }
    text.push_str(&table.finish(declared.len(), &format!("oxidevault-cli run {environment}-- /bin/pwd")));
    write_out(out, &text)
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
