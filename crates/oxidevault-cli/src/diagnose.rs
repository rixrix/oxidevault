//! `diagnose`: what works between this terminal, the desktop and the project, in a fixed
//! order, with one next step for the first check that failed.
//!
//! Every row states what was observed. A refusal by the system gives a sandbox as one
//! possible cause and never as the cause. No value, entry title or credential reaches this
//! module, and no network host is contacted.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]

use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use oxidevault_access::build_id::{self, Comparison};
use oxidevault_access::protocol::{
    BindingState, Code, Operation, PairingUse, ProjectState, ResultBody, VERSION, VaultState,
};
use oxidevault_access::status::StatusError;
use oxidevault_access::template;
use oxidevault_access::terminal_client::{self, Client, Unreachable};
use oxidevault_access::view::{Cell, Tone, cell, plain};
use serde_json::{Map, Value, json};

use crate::render::{self, Style};
use crate::{Failure, Scope, client, declarations, guide, interpreter, project, read_template, run, status};

/// No request here waits for a person, so an answer comes at once or something is wrong.
const ANSWER: Duration = Duration::from_secs(10);
const UNCHECKED: &str = "not checked";

/// The rows for a person, the members for `--json` and the first failure.
#[derive(Default)]
struct Report {
    rows: Vec<(&'static str, Cell)>,
    json: Map<String, Value>,
    first: Option<(&'static str, Failure)>,
    /// What the desktop said about this pairing, once it has answered a paired terminal.
    pairing_use: Option<Option<PairingUse>>,
    /// The checks that a client must have passed to be called ready. Each is set only by
    /// an answer that says so.
    passed: Passed,
}

#[derive(Default)]
struct Passed {
    /// The desktop said that a vault is unlocked.
    vault: bool,
    /// It said that this client may ask now.
    requests: bool,
    /// It said that every alias of the template is ready.
    aliases: bool,
}

impl Report {
    fn good(&mut self, label: &'static str, text: impl Into<String>) {
        self.rows.push((label, cell(text.into(), Tone::Good)));
    }

    fn quiet(&mut self, label: &'static str, text: impl Into<String>) {
        self.rows.push((label, cell(text.into(), Tone::Quiet)));
    }

    /// A failed check. Only the first one gives the error, the next step and the exit status.
    fn failed(&mut self, label: &'static str, text: impl Into<String>, error: &'static str, failure: Failure) {
        self.rows.push((label, cell(text.into(), Tone::Bad)));
        self.first.get_or_insert((error, failure));
    }

    fn set(&mut self, name: &str, value: Value) {
        self.json.insert(name.to_owned(), value);
    }

    fn finish(mut self, json: bool, out: &mut impl Write) -> Result<(), Failure> {
        let Passed {
            vault,
            requests,
            aliases,
        } = self.passed;
        // No failed check is not enough: each check must have been made and passed.
        if self.first.is_none() && !(vault && requests && aliases) {
            let failure = Failure::local(7, "a check was not made, so this client is not called ready")
                .with_next(guide::Guidance::new("run this again in a moment."));
            self.first = Some(("not_checked", failure));
        }
        let style = Style::detect();
        let text = if json {
            self.set("ready", self.first.is_none().into());
            self.set("error", self.first.as_ref().map(|(error, _)| *error).into());
            let next = self.first.as_ref().and_then(|(_, failure)| failure.next.as_ref());
            self.set("next_step", next.map(guide::Guidance::sentence).into());
            render::value_json(&Value::Object(self.json), style.pretty)
        } else {
            render::diagnose_text(&self.rows, self.first.is_none(), style.color)
        };
        out.write_all(text.as_bytes())
            .and_then(|()| out.flush())
            .map_err(|_| Failure::transport())?;
        self.first.map_or(Ok(()), |(_, failure)| Err(failure))
    }
}

/// `diagnose --json` stopped before the first check, for a reason of the environment.
pub(crate) fn refused(failure: Failure, out: &mut impl Write) -> Result<(), Failure> {
    let report = Report {
        first: Some(("invalid_client_label", failure)),
        ..Report::default()
    };
    report.finish(true, out)
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
pub(crate) fn diagnose(
    json: bool,
    skill: Option<&str>,
    program: Option<&OsString>,
    out: &mut impl Write,
) -> Result<(), Failure> {
    let mut report = Report::default();
    let mut paired = connection(&mut report);
    project_rows(&mut report, paired.as_mut());
    masking_row(&mut report);
    report.rows.push(("Search path", plain(run::CHILD_PATH)));
    report.set("search_path", run::CHILD_PATH.into());
    if let Some(program) = program {
        program_row(&mut report, program);
    }
    if let Some(skill) = skill {
        skill_row(&mut report, &build_id::current(), skill);
    }
    report.finish(json, out)
}

/// The Desktop, Protocol, Build and Pairing rows. Gives the connection of a paired terminal.
fn connection(report: &mut Report) -> Option<Client> {
    let opened = client::root()
        .ok()
        .map(|root| (Client::open(&root, ANSWER), root))
        .map(|(opened, root)| {
            opened.map_err(|err| {
                let reason = match err {
                    terminal_client::Failure::Unavailable(reason) => reason,
                    _ => Unreachable::Other,
                };
                (reason, Some(root))
            })
        })
        .unwrap_or(Err((Unreachable::Other, None)));
    let mut link = match opened {
        Ok(link) => link,
        Err((reason, root)) => {
            unreachable(report, reason, root.as_deref());
            report.quiet("Protocol", UNCHECKED);
            report.set("protocol", json!({"client": VERSION, "desktop": null}));
            build_row(report, &build_id::current(), None, true);
            local_pairing(report);
            return None;
        }
    };
    report.good("Desktop", "reachable");
    report.set("desktop", json!({"state": "reachable"}));

    // Asked before authentication, so the version and the build show for any terminal.
    let hello = link.request(Operation::DoctorProbe {
        project: None,
        environment: None,
    });
    let mut desktop_build = None;
    let mut protocol = json!({"client": VERSION, "desktop": VERSION});
    let stopped = match hello {
        Ok((_, ResultBody::Probe { build, .. })) => {
            desktop_build = Some(build);
            None
        }
        Err(terminal_client::Failure::Refused(Code::UnsupportedVersion, wait, desktop)) => {
            protocol["desktop"] = desktop.into();
            let shown = desktop.map_or_else(|| "older".to_owned(), |version| version.to_string());
            Some((
                format!("client {VERSION} · desktop {shown}"),
                "unsupported_version",
                Failure::refusal(Code::UnsupportedVersion, wait, desktop),
            ))
        }
        // It read this version's frame and refused the request, as an older build does.
        Err(terminal_client::Failure::Refused(..)) => None,
        _ => {
            protocol["desktop"] = Value::Null;
            Some((
                "no usable answer".to_owned(),
                "transport_error",
                Failure::transport().with_next(guide::same_release()),
            ))
        }
    };
    report.set("protocol", protocol);
    if let Some((text, error, failure)) = stopped {
        report.failed("Protocol", text, error, failure);
        build_row(report, &build_id::current(), None, true);
        local_pairing(report);
        return None;
    }
    report.good("Protocol", format!("client {VERSION} · desktop {VERSION}"));

    let admitted = client::token_root()
        .map_err(|_| terminal_client::Failure::Unpaired)
        .and_then(|folder| link.authenticate(&folder));
    let desktop_build = desktop_build.as_deref().or(link.desktop_build());
    build_row(report, &build_id::current(), desktop_build, false);
    match admitted {
        Ok(()) => {
            report.good("Pairing", pairing_text("paired"));
            pairing_json(report, "paired");
            Some(link)
        }
        Err(terminal_client::Failure::PairingUnreadable) => {
            unreadable_pairing(report);
            None
        }
        Err(terminal_client::Failure::Unpaired | terminal_client::Failure::Refused(Code::Unpaired, ..)) => {
            unpaired(report);
            None
        }
        Err(other) => {
            pairing_json(report, "unknown");
            report.failed("Pairing", "no usable answer", "transport_error", other.into());
            None
        }
    }
}

fn unreachable(report: &mut Report, reason: Unreachable, root: Option<&Path>) {
    let (state, text) = match reason {
        Unreachable::NoSocket => ("no_socket", "not running, or local access is off"),
        Unreachable::NoListener => ("no_listener", "not answering, a socket was left behind"),
        Unreachable::Refused(_) => ("access_refused", "access refused by the system"),
        Unreachable::NotPrivate => ("not_private", "the socket or its folder is not private to this account"),
        Unreachable::Other => ("error", "could not connect"),
    };
    let failed = root.map(terminal_client::unprivate_path);
    let mut failure = Failure::remote(Code::Unavailable).with_next(guide::unreachable(reason, failed.as_deref()));
    // The usual message would claim more than was observed.
    failure.message = format!("desktop: {text}");
    let mut desktop = json!({"state": state, "socket": guide::socket_path()});
    if let Unreachable::Refused(number) = reason {
        desktop["errno"] = number.into();
    }
    report.set("desktop", desktop);
    report.failed("Desktop", text, state, failure);
}

fn build_row(report: &mut Report, own: &str, desktop: Option<&str>, unchecked: bool) {
    let comparison = desktop.map_or(Comparison::Unknown, |desktop| build_id::compare(own, desktop));
    report.set(
        "build",
        json!({"client": own, "desktop": desktop, "comparison": comparison_name(comparison)}),
    );
    match (comparison, desktop) {
        _ if unchecked => report.quiet("Build", UNCHECKED),
        (Comparison::Same, _) => report.good("Build", "same as the desktop's"),
        (Comparison::Differs, Some(desktop)) => report.failed(
            "Build",
            format!("differs from the desktop's: {own}, desktop {desktop}"),
            "build_differs",
            Failure::local(5, "this CLI and the desktop come from different builds").with_next(guide::same_release()),
        ),
        _ => report.quiet("Build", "cannot be compared (development build)"),
    }
}

fn comparison_name(comparison: Comparison) -> &'static str {
    match comparison {
        Comparison::Same => "same",
        Comparison::Differs => "differs",
        Comparison::Unknown => "unknown",
    }
}

/// The state with the label in use, or the words for the default pairing.
fn pairing_text(state: &str) -> String {
    match client::current_label() {
        Some(label) => format!("{state} as “{label}”"),
        None => format!("{state} (default pairing)"),
    }
}

fn pairing_json(report: &mut Report, state: &str) {
    report.set("pairing", json!({"state": state, "label": client::current_label()}));
}

fn unpaired(report: &mut Report) {
    pairing_json(report, "unpaired");
    let text = pairing_text("not paired");
    report.failed("Pairing", text, "unpaired", Failure::remote(Code::Unpaired));
}

fn unreadable_pairing(report: &mut Report) {
    pairing_json(report, "unreadable");
    let folder = client::token_root().unwrap_or_default();
    report.failed(
        "Pairing",
        "the pairing file cannot be read",
        "pairing_unreadable",
        Failure::local(3, "the pairing file exists and cannot be read or is not private")
            .with_next(guide::pairing_unreadable(&folder)),
    );
}

/// Without an answer from the desktop, only this terminal's own file can be looked at.
fn local_pairing(report: &mut Report) {
    match client::token_root().map(|folder| terminal_client::pairing(&folder)) {
        Ok(Err(terminal_client::Failure::PairingUnreadable)) => unreadable_pairing(report),
        Ok(Ok(())) => {
            pairing_json(report, "unknown");
            report.quiet("Pairing", UNCHECKED);
        }
        _ => unpaired(report),
    }
}

/// The nearest folder above `project`, inside the same repository, that holds the template.
/// It looks only at names, stops at the repository root and follows no link.
fn ancestor(project: &Path, file: &str) -> Option<PathBuf> {
    let holds = |folder: &Path, name: &str| fs::symlink_metadata(folder.join(name));
    let mut found = None;
    for folder in project.ancestors() {
        if folder != project && found.is_none() && holds(folder, file).is_ok_and(|meta| meta.is_file()) {
            found = Some(folder.to_path_buf());
        }
        // A linked worktree has a file of this name, and a repository has a folder.
        if holds(folder, ".git").is_ok_and(|meta| meta.is_dir() || meta.is_file()) {
            return found;
        }
    }
    None
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
/// A row for a client that has to wait, and none for one that may ask. A paused client may
/// still ask for its state, so this is where it learns why its requests are refused. When
/// the desktop gives no answer the check has not been made, and that is a failed check: a
/// client is not called ready while it may be paused.
///
fn pause_row(report: &mut Report, link: &mut Client) {
    let mut answer = link.request(Operation::ClientOverview {});
    // The desktop answers this a few times a second for each client, and `watch` may have
    // asked a moment ago.
    if matches!(answer, Err(terminal_client::Failure::Refused(Code::Busy, ..))) {
        std::thread::sleep(std::time::Duration::from_millis(300));
        answer = link.request(Operation::ClientOverview {});
    }
    let Ok((_, ResultBody::Overview { paused, .. })) = answer else {
        report.set("requests", json!({"state": "unknown"}));
        report.failed(
            "Requests",
            "not checked",
            "requests_unknown",
            Failure::local(7, "OxideVault did not say whether this client may ask now")
                .with_next(guide::Guidance::new("run this again in a moment.")),
        );
        return;
    };
    let Some(pause) = paused else {
        report.set("requests", json!({"state": "open"}));
        report.passed.requests = true;
        return;
    };
    report.set(
        "requests",
        json!({"state": "paused", "seconds_left": pause.seconds_left}),
    );
    let left = pause
        .seconds_left
        .map_or_else(String::new, |seconds| format!(" · {} left", guide::wait_text(seconds)));
    report.failed(
        "Requests",
        format!("paused{left}"),
        "client_paused",
        Failure::refusal(Code::CoolingDown, pause.seconds_left, None),
    );
}

/// The Vault, Project and Template rows.
fn project_rows(report: &mut Report, mut link: Option<&mut Client>) {
    let scope = Scope {
        environment: None,
        file: template::FILE_NAME.to_owned(),
    };
    let folder = project();
    let read = read_template(&scope);
    // The other commands give one answer for a template that is absent and one that cannot be
    // opened. Only an absent one may send the person to another folder's bindings.
    let unopened = read
        .as_ref()
        .is_err_and(|failure| failure.state == Some(StatusError::NoTemplate));
    let absent = unopened && fs::symlink_metadata(&scope.file).is_err_and(|err| err.kind() == ErrorKind::NotFound);
    let above = match &folder {
        Ok(folder) if absent => ancestor(Path::new(folder), &scope.file),
        _ => None,
    };

    let mut known = None;
    let mut asked = false;
    match link.as_mut().map(|link| {
        link.request(Operation::DoctorProbe {
            project: folder.as_ref().ok().cloned(),
            environment: None,
        })
    }) {
        None => vault(report, None),
        Some(Ok((
            _,
            ResultBody::Probe {
                vault: state,
                project,
                pairing_use,
                paired,
                ..
            },
        ))) => {
            // The desktop accepted this pairing a moment ago. An answer that calls the
            // client unpaired, or names no vault state, has checked nothing.
            if paired && state.is_some() {
                report.pairing_use = Some(pairing_use);
                asked = state == Some(VaultState::Unlocked);
                report.passed.vault = asked;
                known = project;
                vault(report, state);
            } else {
                if !paired {
                    // The desktop's last word replaces what the pairing check found.
                    pairing_json(report, "unpaired");
                    if let Some((_, row)) = report.rows.iter_mut().find(|(label, _)| *label == "Pairing") {
                        *row = cell("the desktop no longer accepts it".to_owned(), Tone::Bad);
                    }
                }
                report.set("vault", Value::Null);
                report.failed(
                    "Vault",
                    "the desktop did not say",
                    "vault_unknown",
                    Failure::local(
                        7,
                        "OxideVault accepted this pairing and then did not say what state the vault is in",
                    )
                    .with_next(guide::Guidance::new("run this again in a moment.")),
                );
            }
        }
        Some(Err(terminal_client::Failure::Refused(code, wait, supported))) => {
            report.set("vault", Value::Null);
            let failure = Failure::refusal(code, wait, supported);
            let error = if code == Code::Suspended {
                "suspended"
            } else {
                "refused"
            };
            let text = if code == Code::Suspended {
                "local access is suspended"
            } else {
                "the desktop refused to say"
            };
            report.failed("Vault", text, error, failure);
        }
        Some(_) => {
            report.set("vault", Value::Null);
            report.failed("Vault", "no usable answer", "transport_error", Failure::transport());
        }
    }

    if asked && let Some(link) = link.as_mut() {
        pause_row(report, link);
    }

    let shown = match &folder {
        Ok(folder) => render::tilde(folder, status::home().as_deref()),
        Err(_) => "unavailable".to_owned(),
    };
    let state = match (asked, known) {
        (false, _) => "unknown",
        (true, None) => "not_added",
        (true, Some(ProjectState::Active)) => "added",
        (true, Some(ProjectState::Paused)) => "paused",
        (true, Some(ProjectState::Unreadable)) => "unreadable",
    };
    report.set(
        "project",
        json!({"path": folder.as_ref().ok(), "state": state, "template_in": above}),
    );
    if let Some(above) = &above {
        let text = above.display().to_string();
        let home = status::home();
        report.failed(
            "Project",
            format!("the template is in {}", render::tilde(&text, home.as_deref())),
            "nested_folder",
            Failure::input("this folder has no template, and a folder above it has one")
                .with_next(guide::nested(&text)),
        );
        report.set("template", json!({"file": scope.file, "state": "absent"}));
        report.quiet("Template", UNCHECKED);
        return;
    }
    // Without a usable template the next step is the template, whatever the desktop knows.
    match state {
        "added" => report.good("Project", format!("{shown} · added")),
        "paused" => report.failed(
            "Project",
            format!("{shown} · paused"),
            "project_paused",
            Failure::remote(Code::Suspended).with_next(guide::project_paused()),
        ),
        "not_added" if read.is_ok() => report.failed(
            "Project",
            format!("{shown} · not added"),
            "project_not_added",
            Failure::remote(Code::MissingBinding).with_next(guide::missing(&[], None)),
        ),
        "not_added" => report.quiet("Project", format!("{shown} · not added")),
        "unreadable" => report.quiet(
            "Project",
            format!("{shown} · added, the desktop cannot read its template"),
        ),
        _ => report.quiet("Project", format!("{shown} · {UNCHECKED}")),
    }

    let template = match read {
        Ok(template) => declarations(&template),
        Err(failure) => {
            let (state, text, error, failure) = if absent {
                ("absent", "not in this folder", "no_template", failure)
            } else if unopened {
                let failure = failure.with_next(guide::template_unreadable(&scope.file));
                ("unreadable", "cannot be read", "template_unreadable", failure)
            } else {
                ("invalid", "not valid", "invalid_template", failure)
            };
            report.set("template", json!({"file": scope.file, "state": state}));
            report.failed("Template", format!("{} · {text}", scope.file), error, failure);
            return;
        }
    };
    let total = template.len();
    let answer = match (link, folder) {
        (Some(link), Ok(folder)) if state == "added" || state == "unreadable" => {
            Some(link.request(Operation::CheckBindings {
                project: folder,
                environment: None,
            }))
        }
        _ => None,
    };
    match answer {
        Some(Ok((_, ResultBody::Bindings { bindings }))) => {
            let bound = |alias: &str| bindings.get(alias) == Some(&BindingState::Ready);
            let mut missing: Vec<&str> = template
                .iter()
                .map(|declared| declared.alias.as_str())
                .filter(|alias| !bound(alias))
                .collect();
            let ready = total - missing.len();
            missing.sort_unstable();
            missing.dedup();
            report.set(
                "template",
                json!({"file": scope.file, "state": "valid", "declared": total, "ready": ready, "not_bound": missing}),
            );
            let text = if total == 0 {
                format!("{} · no alias declared", scope.file)
            } else {
                format!("{} · {ready} of {total} ready", scope.file)
            };
            if missing.is_empty() {
                report.passed.aliases = true;
                report.good("Template", text);
            } else {
                let failure = Failure::remote(Code::MissingBinding).with_next(guide::missing(&missing, None));
                report.failed("Template", text, "missing_binding", failure);
            }
        }
        other => {
            report.set(
                "template",
                json!({"file": scope.file, "state": "valid", "declared": total}),
            );
            let text = format!("{} · {total} declared, {UNCHECKED}", scope.file);
            match other {
                None => report.quiet("Template", text),
                Some(Err(terminal_client::Failure::Refused(Code::Busy, ..))) => {
                    report.failed("Template", text, "busy", Failure::remote(Code::Busy));
                }
                Some(Err(failure)) => report.failed("Template", text, "refused", failure.into()),
                Some(Ok(_)) => report.failed("Template", text, "transport_error", Failure::transport()),
            }
        }
    }
}

/// The masking rule of `run` for this pairing. A use that is not set counts as a person's.
fn masking_row(report: &mut Report) {
    let (state, text) = match report.pairing_use {
        None => ("unknown", UNCHECKED),
        Some(Some(PairingUse::Agent)) => ("always", "always, set by the pairing"),
        Some(Some(PairingUse::Person) | None) => ("captured", "when output is captured"),
    };
    let stated = report.pairing_use.flatten();
    report.set("masking", json!({"rule": state, "pairing_use": stated}));
    // The desktop says whose pairing it is with the project's state, after the pairing row.
    let place = report.rows.iter().position(|(label, _)| *label == "Pairing");
    if stated == Some(PairingUse::Agent)
        && let Some((_, pairing)) = place.and_then(|at| report.rows.get_mut(at))
    {
        *pairing = cell(format!("{} · agent", pairing_text("paired")), Tone::Good);
    }
    let after = place.map_or(report.rows.len(), |at| at + 1);
    report.rows.insert(after, ("Masking", plain(text)));
}

fn vault(report: &mut Report, state: Option<VaultState>) {
    report.set("vault", json!(state));
    match state {
        None => report.quiet("Vault", UNCHECKED),
        Some(VaultState::Unlocked) => report.good("Vault", "unlocked"),
        Some(VaultState::Locked) => report.failed("Vault", "locked", "locked", Failure::remote(Code::Locked)),
        Some(VaultState::Closed) => report.failed("Vault", "none is open", "locked", Failure::remote(Code::Locked)),
    }
}

/// Whether the program can start in the child's environment, found as `run` finds it.
fn program_row(report: &mut Report, program: &OsString) {
    let found = program
        .to_str()
        .ok_or_else(|| Failure::input("executable unavailable"))
        .and_then(run::executable);
    let path = match found {
        Ok(path) => path,
        Err(failure) => {
            report.set("program", json!({"state": "not_found"}));
            let failure = failure.with_next(guide::program_absent());
            report.failed("Program", "not found, or not executable", "program_not_found", failure);
            return;
        }
    };
    match interpreter::missing(&path, run::CHILD_PATH) {
        None => {
            report.set("program", json!({"state": "no_fault", "path": path}));
            report.good("Program", "no fault found");
        }
        Some(name) => {
            report.set(
                "program",
                json!({"state": "interpreter_missing", "path": path, "interpreter": name}),
            );
            report.failed(
                "Program",
                format!("needs {name}, which cannot start in the child's environment"),
                "interpreter_missing",
                Failure::local(5, "the program's interpreter cannot start in the child's environment")
                    .with_next(guide::interpreter_missing()),
            );
        }
    }
}

/// Whether a skill text came from this build. Nothing else is known about a coding tool.
fn skill_row(report: &mut Report, own: &str, skill: &str) {
    let comparison = build_id::compare(own, skill);
    report.set("skill_build", comparison_name(comparison).into());
    match comparison {
        Comparison::Same => report.good("Skill", "from this build"),
        Comparison::Unknown => report.quiet("Skill", "cannot be compared"),
        Comparison::Differs => report.failed(
            "Skill",
            "from another build",
            "skill_differs",
            Failure::local(5, "the skill text comes from another build").with_next(guide::skill_differs()),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A report in which no check failed and none was made is not a ready one.
    #[test]
    fn a_report_without_its_checks_is_not_ready() {
        for passed in [
            Passed::default(),
            Passed {
                vault: true,
                requests: true,
                aliases: false,
            },
            Passed {
                vault: true,
                requests: false,
                aliases: true,
            },
            Passed {
                vault: false,
                requests: true,
                aliases: true,
            },
        ] {
            let report = Report {
                passed,
                ..Report::default()
            };
            let mut out = Vec::new();
            let failure = report.finish(true, &mut out).expect_err("not ready");
            let document: Value = serde_json::from_slice(&out).expect("one document");
            assert_eq!(
                (failure.status, &document["ready"], &document["error"]),
                (7, &false.into(), &"not_checked".into())
            );
        }
        let all = Passed {
            vault: true,
            requests: true,
            aliases: true,
        };
        let report = Report {
            passed: all,
            ..Report::default()
        };
        assert!(report.finish(true, &mut Vec::new()).is_ok());
    }

    /// The rows with explicit builds, so they hold for a test run of any build.
    #[test]
    fn the_build_and_skill_rows_follow_the_comparison() {
        let (own, dev) = ("0.7.0+a1", "0.7.0+dev");
        for (own, other, name, build, skill) in [
            (own, own, "same", None, None),
            (own, "0.7.0+a2", "differs", Some("build_differs"), Some("skill_differs")),
            (dev, "0.7.1+a1", "differs", Some("build_differs"), Some("skill_differs")),
            (own, dev, "unknown", None, None),
            (dev, dev, "unknown", None, None),
            (own, "0.7.0-+a1", "unknown", None, None),
        ] {
            let mut report = Report::default();
            build_row(&mut report, own, Some(other), false);
            assert_eq!(report.json["build"]["comparison"], name, "{own} {other}");
            assert_eq!(report.first.map(|(error, _)| error), build, "{own} {other}");
            let mut report = Report::default();
            skill_row(&mut report, own, other);
            assert_eq!(report.json["skill_build"], name, "{own} {other}");
            assert_eq!(report.first.map(|(error, _)| error), skill, "{own} {other}");
        }
    }

    #[test]
    fn the_search_for_a_template_stays_in_the_repository() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path().canonicalize().unwrap();
        let (repo, deep) = (top.join("repo"), top.join("repo/a/b"));
        fs::create_dir_all(&deep).unwrap();
        let file = template::FILE_NAME;
        fs::write(top.join(file), "A=b\n").unwrap();
        // Outside a repository nothing is named.
        assert_eq!(ancestor(&deep, file), None);
        fs::create_dir(repo.join(".git")).unwrap();
        // The template above the repository root is out of reach.
        assert_eq!(ancestor(&deep, file), None);
        // A link is not followed.
        std::os::unix::fs::symlink(top.join(file), repo.join("a").join(file)).unwrap();
        assert_eq!(ancestor(&deep, file), None);
        fs::write(repo.join(file), "A=b\n").unwrap();
        assert_eq!(ancestor(&deep, file), Some(repo.clone()));
        // The root of a nested repository, or of a linked worktree, ends the search.
        fs::write(deep.join(".git"), "gitdir: elsewhere\n").unwrap();
        assert_eq!(ancestor(&deep, file), None);
    }
}
