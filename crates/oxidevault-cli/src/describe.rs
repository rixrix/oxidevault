//! `describe`: each key of the project template with its kind, alias, purpose and state,
//! so an agent can learn what a project needs without reading a value.
//!
//! A literal's text is never printed, although a literal is not a secret by the template's
//! rules. The comments are written by whoever edits the project, so they are cleaned like
//! every text from outside.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]

use std::io::Write;

use oxidevault_access::protocol::{BindingState, Code, DescribedKey, KeyKind, MAX_LISTED_NAME, Operation, ResultBody};
use oxidevault_access::status::StatusError;
use oxidevault_access::template::{Template, Value};
use serde_json::json;

use crate::client::Client;
use crate::render::{self, Style};
use crate::{Failure, Scope, guide, project, read_template};

/// The keys of a folder that the desktop does not know. The template is this folder's own,
/// so nothing in it is bound here, whatever another folder of the repository has.
fn unbound(template: &Template) -> Vec<DescribedKey> {
    template
        .entries()
        .iter()
        .map(|(name, value)| {
            let (kind, alias, state) = match value {
                Value::Literal(_) => (KeyKind::Literal, None, BindingState::Ready),
                Value::Alias(alias) => (KeyKind::Vault, Some(alias.clone()), BindingState::Missing),
            };
            DescribedKey {
                name: name.clone(),
                kind,
                alias,
                purpose: template.purpose(name).map(str::to_owned),
                state,
            }
        })
        .collect()
}

/// The protocol lists shorter names than a template may hold. This is asked before the
/// desktop is, so a folder that is added and one that is not get the same answer.
fn listable(template: &Template, file: &str) -> Result<(), Failure> {
    let long = |name: &str| name.len() > MAX_LISTED_NAME;
    let found = template
        .entries()
        .iter()
        .find(|(key, value)| long(key) || matches!(value, Value::Alias(alias) if long(alias)));
    let Some((key, _)) = found else {
        return Ok(());
    };
    let shown: String = key.chars().take(80).collect();
    Err(Failure::input(&format!(
        "key {shown}: a key or alias longer than {MAX_LISTED_NAME} bytes cannot be listed"
    ))
    .with_next(guide::name_too_long(file))
    .with_state(StatusError::InvalidTemplate))
}

fn keys(scope: &Scope, project: &str) -> Result<Vec<DescribedKey>, Failure> {
    let template = read_template(scope)?;
    listable(&template, &scope.file)?;
    let answer = Client::authenticated().and_then(|mut client| {
        client.request(Operation::Describe {
            project: project.to_owned(),
            environment: scope.environment.clone(),
        })
    });
    match answer {
        Ok((_, ResultBody::Described { keys })) => Ok(keys),
        Ok(_) => Err(Failure::transport()),
        Err(failure) if failure.remote == Some(Code::MissingBinding) => Ok(unbound(&template)),
        Err(failure) => Err(failure),
    }
}

/// Stopped before the desktop was asked, or refused by it. With `--json` stdout still holds
/// one document of the same shape.
pub(crate) fn refused(json: bool, scope: &Scope, failure: Failure, out: &mut impl Write) -> Result<(), Failure> {
    if json {
        let value = json!({
            "project": project().ok(),
            "environment": scope.environment,
            "keys": [],
            "error": failure.state.unwrap_or(StatusError::TransportError).as_str(),
            "next_step": failure.next.as_ref().map(guide::Guidance::sentence),
        });
        write_out(out, &render::value_json(&value, Style::detect().pretty))?;
    }
    Err(failure)
}

fn write_out(out: &mut impl Write, text: &str) -> Result<(), Failure> {
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|_| Failure::transport())
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
/// The listing answers the question, so a key that is not ready is a state in it and not a
/// failure of the command.
pub(crate) fn describe(json: bool, scope: &Scope, out: &mut impl Write) -> Result<(), Failure> {
    let listed = project().and_then(|project| Ok((keys(scope, &project)?, project)));
    let (keys, project) = match listed {
        Ok(listed) => listed,
        Err(failure) => return refused(json, scope, failure, out),
    };
    let style = Style::detect();
    let text = if json {
        let value = json!({
            "project": project,
            "environment": scope.environment,
            "keys": keys,
            "error": null,
            "next_step": null,
        });
        render::value_json(&value, style.pretty)
    } else {
        render::describe_text(&keys, style.color)
    };
    write_out(out, &text)?;
    let mut missing: Vec<&str> = keys
        .iter()
        .filter(|key| key.state == BindingState::Missing)
        .filter_map(|key| key.alias.as_deref())
        .collect();
    missing.sort_unstable();
    missing.dedup();
    if !missing.is_empty() {
        guide::show(&guide::missing(&missing, scope.environment.as_deref()));
    }
    Ok(())
}
